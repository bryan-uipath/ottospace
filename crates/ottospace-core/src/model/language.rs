//! What a language server says of the code in the editor (`language`): which servers run, for which
//! repositories, and the hover or completion list (`completion`) on show. A server runs as the user and reads their code, so it starts only
//! in a repository the user turned on, once they are in a file of it. The shell runs them (`language_wanted`) and asks
//! (`Effect::LanguageAsk`). Design: `docs/ai/language-support/plan.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::completion::{Offer, Word, name_start, names};
use super::hint::{Call, Hint};
use super::problems::{Fault, Problems};
use super::rail_review::RAIL;
use super::references::Reference;
use super::rename::{Changed, Renaming};
use super::stops::Stops;
use super::{Action, Effect, Kind, Mode, Model, Origin, PaneId};
use crate::buffer::{Buffer, Splice};
use crate::caret::Stamp;
use crate::edit;
use crate::features::Feature;
use crate::inline_input::InlineInput;
use crate::layout::Axis;
use crate::viewer::{Lang, Viewer, lang_of};
use crate::vim_places::place;

pub(crate) const USERS_ALONE: &str = "only the user asks a language server, or turns one on";
pub(crate) const SHELLS_ALONE: &str = "only Taloplex says what a language server said";
/// The most servers at once: each may hold gigabytes. The least lately used goes.
const MOST: usize = 2;
/// How long one runs on with no file of its repository open.
const IDLE_MS: u64 = 5 * 60 * 1000;
/// How long the caret rests on a word before its uses are asked for: not at each word it passes.
const REST_MS: u64 = 150;
/// The longest line whose uses are lit, in bytes: as the longest that wraps.
pub const LONGEST: usize = 20_000;

/// One action (`Action::Language`).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// ⌘Y, vim's `gh` and `K`: what the word at the caret is. Again: closed.
    Hover,
    /// F12, vim's `gd`, a ⌘-click: the caret to where the word at it is defined.
    Definition,
    /// ⇧F12, vim's `gr`: where the word at the caret is used, in its repository (`references`).
    References,
    /// F2: the name at the caret, to change everywhere (`rename`).
    Rename,
    /// ⇧⌘Space: the parameters of the call the caret is in (`hint`).
    Call,
    /// As `Answer`, to a `Want::Call`. None: it is in no call.
    Called {
        ask: u64,
        said: Result<Option<Call>, String>,
    },
    /// ⌃-, vim's ⌃O: back to where the last `Definition` was asked, or a reference gone to.
    Back,
    /// ⌃Space, ⌥Esc: what may finish the word at the caret.
    Complete,
    /// ↑ ↓ in the list.
    Move {
        delta: i32,
    },
    /// ↵, ⇥ or a click: row `row` of the list, typed.
    Take {
        row: usize,
    },
    /// The status bar's click, after `Focus`: as `Hover`, which starts the server, but asked anew over a card on show.
    Start,
    /// ⇥, ⇧⇥: to the next place to fill in of the snippet taken, or the one before.
    Stop {
        back: bool,
    },
    /// F8, ⇧F8, vim's `]d` and `[d`: to the file's error or warning so many on.
    Problem {
        delta: i32,
    },
    /// Starts the server in the repository the hover asks about, from now on.
    TurnOn,
    Close,
    /// Where `file` is, as `Effect::LanguagePlace` asked; none: in no repository.
    Placed {
        file: String,
        place: Option<Place>,
    },
    /// `file` as it is now, as `Effect::LanguageRead` number `read` asked; none: not to be read. `line`: where in it,
    /// from 0, the diff's row asked with it is; none: a removed line.
    Read {
        read: u64,
        file: String,
        text: Option<String>,
        line: Option<u32>,
    },
    /// `repo`'s server ended, or did not start, and why.
    Ended {
        repo: String,
        why: String,
    },
    /// What `repo`'s server is at now.
    At {
        repo: String,
        at: Doing,
    },
    /// The answer to `Effect::LanguageAsk`: markdown, none when it knows nothing there, or why it failed.
    Answer {
        ask: u64,
        said: Result<Option<String>, String>,
    },
    /// As `Answer`, to a `Want::Definition`.
    Found {
        ask: u64,
        said: Result<Option<Spot>, String>,
    },
    /// As `Answer`, to a `Want::References`: none, if it names no place.
    Referred {
        ask: u64,
        said: Result<Vec<Reference>, String>,
    },
    /// As `Answer`, to a `Want::Rename`: the name, if it may be changed.
    Renames {
        ask: u64,
        said: Result<String, String>,
    },
    /// The answer to `Effect::LanguageRename`: each file it changes.
    Renamed {
        ask: u64,
        said: Result<Vec<Changed>, String>,
    },
    /// As `Answer`, to a `Want::Completion`.
    Offered {
        ask: u64,
        said: Result<Vec<Offer>, String>,
    },
    /// The answer to `Effect::LanguageAdds`: what else an offer taken changes, in the text `revision` is.
    Added {
        ask: u64,
        revision: Revision,
        said: Result<Vec<Edit>, String>,
    },
    /// It is `now`, the caret where it was (`Model::language_rests`).
    Rest {
        now: u64,
    },
    /// As `Answer`, to a `Want::Uses`: none if it failed, which is never said. `utf16`: as `Spot`'s.
    Used {
        ask: u64,
        uses: Vec<Use>,
        utf16: bool,
    },
    /// As `Used`, to a `Want::Leads`: how many places elsewhere define it.
    Leads {
        ask: u64,
        places: usize,
    },
    /// As `Used`, to a `Want::Problems`, or why it failed.
    Faults {
        ask: u64,
        faults: Result<Vec<Fault>, String>,
        utf16: bool,
    },
    /// `repo`'s server says what it found wrong may have changed.
    Again {
        repo: String,
    },
}

/// `text` in the place of what is between two places of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub from: Spot,
    pub to: Spot,
    pub text: String,
}

/// An offer taken whose other edits are asked for.
#[derive(Clone, Debug)]
struct Adds {
    ask: u64,
    pane: PaneId,
    file: String,
    /// The caret before it was taken, and its file's version after.
    head: usize,
    version: u64,
    /// What it typed, and where that ends now.
    text: String,
    end: usize,
}

impl Adds {
    /// What it typed is still there.
    fn reads(&self, buffer: &Buffer) -> bool {
        buffer.text().get(..self.end).is_some_and(|text| text.ends_with(&self.text))
    }

    fn failed(&self, why: &str) -> Effect {
        let [word, why] = [&self.text, why].map(crate::transcript::clean);
        Effect::Failed { text: format!("{word} was not imported. TypeScript's server: {why}") }
    }
}

/// Where a file uses a name: its line, from 0, and the columns it is between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    pub line: usize,
    pub columns: [usize; 2],
}

/// What is asked about the word at the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Hover,
    Definition,
    References,
    /// Whether it may be renamed, and what from.
    Rename,
    Completion,
    /// The call the caret is in.
    Call,
    /// Where else its file uses it: asked by itself, once the caret rests there.
    Uses,
    /// How many other places define it: asked with `Uses`.
    Leads,
    /// Of its whole file: what is wrong in it, asked by itself too.
    Problems,
}

/// A place in a file (its real path), as a server says it: `column` counts UTF-16 units, or bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub utf16: bool,
}

impl Spot {
    pub(super) fn byte(&self, buffer: &Buffer) -> usize {
        byte_in(buffer, [self.line as usize, self.column as usize], self.utf16)
    }
}

/// The byte of `buffer` at a line and a column, as a server says it.
pub(super) fn byte_in(buffer: &Buffer, [line, column]: [usize; 2], utf16: bool) -> usize {
    buffer.snap(buffer.line_start(line) + units_in(buffer.line(line), column, utf16))
}

/// The bytes of `units` of `text`, as a server counts them.
pub(super) fn units_in(text: &str, units: usize, utf16: bool) -> usize {
    if utf16 { edit::byte_at(text, units) } else { units.min(text.len()) }
}

/// Where a definition was asked.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Asked {
    pub(super) pane: PaneId,
    /// `pane` is a diff, whose own caret stays where it was asked; `spot` is that place in the file.
    diff: bool,
    pub(super) spot: Spot,
}

/// Where a definition was asked, and the line it led to: the way back.
#[derive(Clone, Debug)]
struct Came {
    from: PaneId,
    diff: bool,
    spot: Spot,
    to: (PaneId, String, u32),
}

impl Came {
    /// Within one file: vim's own jump.
    fn within(&self) -> bool {
        !self.diff && self.spot.file == self.to.1
    }
}

/// The most ways back kept.
const WAYS: usize = 100;

impl Step {
    pub(super) fn users(&self) -> bool {
        matches!(self, Step::Hover | Step::Definition | Step::Back | Step::Start | Step::TurnOn | Step::Close)
            || matches!(self, Step::Complete | Step::Move { .. } | Step::Take { .. } | Step::Stop { .. })
            || matches!(self, Step::Problem { .. } | Step::References | Step::Rename | Step::Call)
    }
}

/// A file's repository (its main checkout: what is turned on) and the checkout it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    pub checkout: String,
}

/// What a server that runs is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    Starting,
    Ready,
    /// Long work, in its own words: `Indexing`.
    Working(String),
}

/// The server of the file the user is in, as the status bar says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The file is being read, or its repository looked for: for a moment, as it opens.
    Placing,
    /// None runs, and why.
    Off(&'static str),
    Runs(Doing),
    /// It is ready, and the file has so many errors and warnings.
    Finds([usize; 2]),
    /// It ended by itself, and why.
    Stopped(String),
}

impl Status {
    /// `TypeScript`, once it only waits to be asked; else what it is at too.
    pub fn text(&self) -> String {
        let at = match self {
            Status::Placing | Status::Runs(Doing::Ready) => return "TypeScript".into(),
            Status::Off(_) => "off",
            Status::Runs(Doing::Starting) => "starting…",
            Status::Runs(Doing::Working(what)) => what,
            Status::Finds(counts) => {
                let said = counts.iter().zip(["error", "warning"]).filter(|(n, _)| **n > 0);
                let said = said.map(|(n, of)| format!("{n} {of}{}", if *n == 1 { "" } else { "s" }));
                &said.collect::<Vec<_>>().join(", ")
            }
            Status::Stopped(_) => "stopped",
        };
        format!("TypeScript: {at}")
    }

    /// A click asks of the word at the caret, which starts it, or says what stands in the way.
    pub fn starts(&self) -> bool {
        matches!(self, Status::Off(_) | Status::Stopped(_))
    }
}

/// A server that runs.
#[derive(Clone, Debug, PartialEq)]
struct Server {
    repo: String,
    at: Doing,
    /// Since when no file of its is open.
    idle: Option<u64>,
}

/// The hover on show: of the place it was asked at, gone once the caret or the text is elsewhere. A completion
/// list goes on while its word is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub pane: PaneId,
    pub want: Want,
    pub shows: Shows,
    /// Its question's number, once asked.
    pub ask: u64,
    pub file: String,
    pub(super) at: At,
    /// Of a diff's row: found in the file as it is now by read `ask`, then at `now`.
    diff: bool,
    now: Option<usize>,
    /// A completion's.
    pub(super) word: Option<Word>,
    /// The offer the user moved to, by its number.
    pub(super) moved: Option<usize>,
    /// A completion asked by typing alone: it shows once it has something to offer.
    pub quiet: bool,
}

impl Hover {
    /// Its place in its file is known: a diff's, once that is read.
    pub(super) fn placed(&self) -> bool {
        !self.diff || self.now.is_some()
    }

    /// Where in its file it is of: the caret, or in a diff its place in the file as it is now.
    pub fn byte(&self) -> usize {
        self.now.unwrap_or(self.at.1)
    }
}

/// The word the caret is in, and the revision of its file: in a diff, of that as it is now.
#[derive(Clone, Debug, PartialEq)]
struct Rests {
    pane: PaneId,
    file: String,
    text: Option<Revision>,
    word: Range<usize>,
}

/// Its uses in its file, lit until the caret or the text is elsewhere.
#[derive(Clone, Debug)]
struct Uses {
    of: Rests,
    /// When the caret came: none until the shell says the time (`Step::Rest`), `Model::now` being up to a second old.
    since: Option<u64>,
    /// The last question about them: a diff's row looked for in the file as it is now, then its server's. None:
    /// the caret may still move on.
    asked: Option<u64>,
    /// By line, the bytes in it.
    found: BTreeMap<usize, Vec<Range<usize>>>,
    /// The question of where else it is defined, then in how many places.
    leads_asked: Option<u64>,
    leads: usize,
}

/// Said of a diff's removed row.
const REMOVED: &str = "This line is removed: only the file as it is now is read.";
/// Of one the file does not say there now.
const MOVED: &str = "This line has moved or changed since.";
/// Of a diff's page of the file as it was.
const BEFORE: &str = "This is the file as it was. gb shows it as it is now.";
/// Of a rename asked there.
const DIFF: &str = "Rename it in the file itself: F12 goes to one.";
/// Of a change to a commit that is not checked out.
const ELSEWHERE: &str = "This change is not checked out here.";

/// The text's revision, the caret and the view's top.
type At = (Revision, usize, u32);

/// Which text a file has: a file read again counts its versions from 0 again, so what it was read as too.
pub type Revision = (Stamp, u64);

#[derive(Clone, Debug, PartialEq)]
pub enum Shows {
    /// No server reads such a file.
    Unread,
    /// Nor this row of a diff, and why.
    Past(&'static str),
    /// The settings name no server for it.
    Setup,
    /// Its repository is being looked for.
    Placing,
    NoRepo,
    /// Turn the server on in this repository?
    Trust {
        repo: String,
    },
    Waiting,
    Text(String),
    Offers(Vec<Offer>),
    Nothing,
    Failed(String),
    /// A new name for `was` is typed in it (`InlineInput::Rename`); `wrong`: why ↵ did not take it.
    Naming {
        was: String,
        wrong: Option<&'static str>,
    },
    /// What a rename did, or why it did nothing.
    Said(Result<String, String>),
}

/// A server to run, as the shell is to have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub repo: String,
    pub program: String,
    /// The checkouts with a file open.
    pub folders: BTreeSet<String>,
    pub files: BTreeMap<String, Revision>,
}

/// A file no editor has open, but a diff.
#[derive(Debug, Default)]
struct After {
    /// As last read; none: not yet, or not to be.
    buffer: Option<Buffer>,
    /// Counts its texts.
    version: u64,
    /// The read it is of.
    read: u64,
    /// It is as its diff shows it: else it is to be read again.
    fresh: bool,
}

impl After {
    fn revision(&self) -> Revision {
        (None, self.version)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Language {
    /// `editor.language_servers.typescript`.
    typescript: Option<String>,
    /// `editor.suggest_as_you_type`.
    pub(super) suggests: bool,
    /// `language_repos`: those the user turned on.
    repos: BTreeSet<String>,
    /// The open files placed so far; `None`: asked, not answered.
    pub(super) places: BTreeMap<String, Option<Option<Place>>>,
    /// The one used last first.
    servers: Vec<Server>,
    /// The repositories whose server ended by itself, and why: it starts again at the next question there, never before.
    ended: BTreeMap<String, String>,
    /// The viewer the user is in: its repository's server starts once the file is placed. Never a client's
    /// doing, or time's.
    entered: Option<PaneId>,
    pub(super) hover: Option<Hover>,
    /// The word after a `.` whose list, come by itself, was closed.
    pub(super) closed: Option<(PaneId, Word)>,
    uses: Option<Uses>,
    pub(super) problems: Problems,
    adds: Vec<Adds>,
    pub(super) renaming: Vec<Renaming>,
    pub(super) hint: Option<Hint>,
    /// The saves of files no viewer has open, a rename's.
    pub(super) writes: BTreeSet<u64>,
    /// Those of the snippet taken last.
    pub(super) stops: Option<Stops>,
    pub(super) asks: u64,
    /// The files open in a diff alone.
    afters: BTreeMap<String, After>,
    came: Vec<Came>,
    /// A place gone to, in a viewer that may not have read its file yet.
    landing: Option<(PaneId, Spot)>,
}

impl Language {
    pub(super) fn read_as(&mut self, settings: &crate::settings::Settings) {
        let was = self.typescript.take();
        self.typescript = settings.editor.language_servers.typescript.clone().filter(|path| !path.is_empty());
        self.suggests = settings.editor.suggest_as_you_type.unwrap_or(true);
        self.hover.take_if(|hover| hover.quiet && !self.suggests);
        // Its server may be another now.
        self.hint = None;
        self.repos = settings.language_repos.iter().cloned().collect();
        if self.typescript != was {
            self.ended.clear();
        }
    }

    fn place(&self, file: &str) -> Option<&Place> {
        self.places.get(file)?.as_ref()?.as_ref()
    }

    /// `file`'s repository, if the user turned it on.
    pub(super) fn on(&self, file: &str) -> Option<&Place> {
        self.place(file).filter(|place| self.repos.contains(&place.repo))
    }
}

/// TypeScript's server reads `file`.
fn typescript(file: &str) -> bool {
    matches!(lang_of(file), Some(Lang::TypeScript | Lang::Tsx | Lang::JavaScript))
}

/// The file viewer `view` types into, if a server reads it.
fn read(view: &Viewer) -> Option<&str> {
    view.file.as_deref().filter(|file| view.types() && typescript(file))
}

impl Model {
    pub(super) fn language_refusal(step: &Step, origin: Origin) -> Option<&'static str> {
        match step.users() {
            true => (origin != Origin::User).then_some(USERS_ALONE),
            false => (origin != Origin::System).then_some(SHELLS_ALONE),
        }
    }

    pub fn language_hover(&self) -> Option<&Hover> {
        self.language.hover.as_ref()
    }

    /// The hover, once it shows something.
    pub fn language_shown(&self) -> Option<&Hover> {
        self.language.hover.as_ref().filter(|hover| !hover.quiet || self.completions().is_some())
    }

    /// `file`'s server runs, past its start.
    pub(super) fn language_ready(&self, file: &str) -> bool {
        let at = self.language.on(file).and_then(|place| self.language_at(&place.repo));
        at.is_some_and(|at| *at != Doing::Starting)
    }

    /// The file a diff in viewer `pane` is of, if a server may read its lines: TypeScript, checked out.
    fn diff_file(&self, pane: PaneId) -> Option<String> {
        let shown = pane != RAIL || self.rail_open().is_some();
        self.viewer(pane).filter(|view| shown && view.diff && view.caret.is_some())?;
        self.file_path(pane).filter(|path| typescript(path) && !self.diff_away(pane))
    }

    /// Diff `pane` is of a commit that is not checked out: a pull request's, not one picked of the branch's own.
    fn diff_away(&self, pane: PaneId) -> bool {
        let own = || {
            let change = self.rail_commit().and_then(|_| self.city_change(super::city::At::Rail));
            pane == RAIL && change.is_some_and(|change| change.head.is_none())
        };
        self.viewer(pane).and_then(|view| view.base.as_ref()).is_some_and(|base| base.head.is_some()) && !own()
    }

    /// The file of viewer `pane` a server reads: the one typed into, or a diff's as it is now.
    pub(super) fn language_file(&self, pane: PaneId) -> Option<String> {
        self.viewer(pane).and_then(read).map(str::to_string).or_else(|| self.diff_file(pane))
    }

    /// What `key` in the focused editor or diff asks of a server, or of the hover on show.
    pub(super) fn language_key(&self, key: &str) -> Option<Step> {
        let pane = self.keyboard_viewer().filter(|pane| self.viewer(*pane).is_some_and(|view| view.caret.is_some()))?;
        if !self.features.on(Feature::Language) || pane == super::editor::DRAFT {
            return None;
        }
        // A search typed, or `r` waiting for its character: ↵ and Esc are vim's.
        let vim = self.viewer(pane)?.vim.as_ref();
        if !matches!(key, "cmd-y" | "cmd-shift-space" | "f2" | "f12" | "shift-f12" | "f8" | "shift-f8")
            && vim.is_some_and(|vim| vim.search().is_some() || vim.pending().is_some())
        {
            return None;
        }
        if let Some(step) = self.completion_key(key) {
            return Some(step);
        }
        let stops = self.stops_in(pane);
        match (key, &self.language.hover) {
            ("ctrl-space" | "alt-escape", _) if self.completes(pane) => Some(Step::Complete),
            ("cmd-shift-space", _) if self.completes(pane) => Some(Step::Call),
            ("cmd-y", _) => Some(Step::Hover),
            ("f2", _) => Some(Step::Rename),
            ("f12", _) => Some(Step::Definition),
            ("shift-f12", _) => Some(Step::References),
            ("f8" | "shift-f8", _) => Some(Step::Problem { delta: if key == "f8" { 1 } else { -1 } }),
            // One that came by itself goes as Esc leaves Insert; hidden with nothing to offer, Esc is the editor's.
            ("escape", Some(hover)) if !hover.quiet => Some(Step::Close),
            ("escape", _) => {
                let call = self.language.hint.is_some();
                (vim.is_none() && (stops || call || self.hover_comes())).then_some(Step::Close)
            }
            ("tab", _) if stops => Some(Step::Stop { back: false }),
            ("shift-tab", _) if stops => Some(Step::Stop { back: true }),
            ("enter", Some(Hover { shows: Shows::Trust { .. }, .. })) => Some(Step::TurnOn),
            _ => None,
        }
    }

    /// The hover is on show, or may yet be: not one that came by itself, hidden with nothing to offer.
    fn hover_comes(&self) -> bool {
        let comes = |hover: &Hover| !hover.quiet || hover.shows == Shows::Waiting || self.completions().is_some();
        self.language.hover.as_ref().is_some_and(comes)
    }

    pub(super) fn language_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::Hover if self.language_shown().is_some() => self.language.hover = None,
            Step::Hover => self.hover_ask(Want::Hover, effects),
            Step::Start => {
                self.language.hover = None;
                self.hover_ask(Want::Hover, effects);
            }
            Step::Definition => self.hover_ask(Want::Definition, effects),
            Step::References => self.hover_ask(Want::References, effects),
            Step::Rename => self.hover_ask(Want::Rename, effects),
            Step::Call => self.hint_ask(effects),
            Step::Called { ask, said } => self.hint_told(ask, said),
            Step::Renames { ask, said } => self.rename_starts(ask, said),
            Step::Renamed { ask, said } => self.renamed(ask, said, effects),
            Step::Referred { ask, said } => self.references_found(ask, said, effects),
            Step::Complete => self.hover_ask(Want::Completion, effects),
            Step::Move { delta } => self.completion_move(delta),
            Step::Problem { delta } => self.problem_go(delta, effects),
            Step::Take { row } => self.completion_take(row, effects),
            Step::Stop { back } => self.stop_go(back, effects),
            Step::Offered { ask, said } => self.completion_offered(ask, said),
            Step::Back => {
                if let Some(at) = self.way_back(false) {
                    self.way_go(at, effects);
                }
            }
            Step::TurnOn => {
                let Some(Hover { shows: Shows::Trust { repo }, .. }) = &self.language.hover else { return };
                effects.push(Effect::SaveLanguageRepo { repo: repo.clone() });
                self.language.repos.insert(repo.clone());
            }
            Step::Close => {
                let shows = self.hover_comes();
                let hint = self.language.hint.take_if(|hint| !shows || !hint.shown());
                self.language.stops.take_if(|_| !shows && hint.is_none());
                self.hover_close();
            }
            Step::Placed { file, place } => {
                self.language.places.entry(file).and_modify(|known| *known = Some(place));
            }
            Step::Read { read, file, text, line } => self.after_read(read, file, text, line, effects),
            Step::Ended { repo, why } => {
                let Language { servers, places, hover, adds, .. } = &mut self.language;
                let Some(at) = servers.iter().position(|server| server.repo == repo) else { return };
                servers.remove(at);
                let of = |file: &String| matches!(places.get(file), Some(Some(Some(place))) if place.repo == repo);
                if let Some(hover) = hover.as_mut().filter(|hover| hover.shows == Shows::Waiting && of(&hover.file)) {
                    hover.shows = Shows::Failed(why.clone());
                }
                adds.retain(|adds| {
                    let gone = of(&adds.file);
                    effects.extend(gone.then(|| adds.failed(&why)));
                    !gone
                });
                self.rename_ended(&repo, effects);
                self.language.ended.insert(repo, why);
            }
            Step::At { repo, at } => {
                let server = self.language.servers.iter_mut().find(|server| server.repo == repo);
                server.into_iter().for_each(|server| server.at = at.clone());
            }
            Step::Answer { ask, said } => {
                let asked = |hover: &&mut Hover| hover.ask == ask && hover.shows == Shows::Waiting;
                if let Some(hover) = self.language.hover.as_mut().filter(asked) {
                    hover.shows = match said {
                        Ok(Some(text)) => Shows::Text(text),
                        Ok(None) => Shows::Nothing,
                        Err(why) => Shows::Failed(why),
                    };
                }
            }
            Step::Added { ask, revision, said } => self.addition_made(ask, revision, said, effects),
            Step::Rest { now } => {
                self.uses_rest(now, effects);
                self.problems_rest(now, effects);
            }
            Step::Faults { ask, faults, utf16 } => self.problems_found(ask, faults, utf16),
            Step::Again { repo } => self.problems_again(&repo),
            Step::Used { ask, uses, utf16 } => self.uses_found(ask, &uses, utf16),
            Step::Leads { ask, places } => {
                let asked = self.language.uses.as_mut().filter(|uses| uses.leads_asked == Some(ask));
                asked.into_iter().for_each(|uses| uses.leads = places);
            }
            Step::Found { ask, said } => {
                let asked = |hover: &&mut Hover| hover.ask == ask && hover.shows == Shows::Waiting;
                let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
                match said {
                    Ok(Some(spot)) => {
                        // Under the sneak labels, say, nothing moves.
                        let here = self.keyboard_viewer();
                        let hover = self.language.hover.take().filter(|hover| here == Some(hover.pane));
                        if let Some((from, _)) = hover.and_then(|hover| self.asked_at(&hover)) {
                            self.definition_go(from, spot, effects);
                        }
                    }
                    Ok(None) => hover.shows = Shows::Nothing,
                    Err(why) => hover.shows = Shows::Failed(why),
                }
            }
        }
    }

    /// What `repo`'s server was last said to be at.
    pub fn language_at(&self, repo: &str) -> Option<&Doing> {
        self.language.servers.iter().find(|server| server.repo == repo).map(|server| &server.at)
    }

    /// The server of the focused file, if one reads such a file.
    pub fn language_status(&self) -> Option<Status> {
        let pane = self.status_pane().filter(|_| self.features.on(Feature::Language))?;
        let view = self.viewer(pane.id)?;
        let Some(file) = self.language_file(pane.id) else {
            let comes = view.caret.is_none() && super::caret::typed_in_place(view);
            let of = matches!(&pane.kind, Kind::File { path } if typescript(path));
            return (comes && of).then_some(Status::Placing);
        };
        let language = &self.language;
        if language.typescript.is_none() {
            return Some(Status::Off("no server is named in editor.language_servers"));
        }
        let place = match language.places.get(&file) {
            Some(Some(Some(place))) => place,
            Some(Some(None)) => return Some(Status::Off("this file is in no repository")),
            _ => return Some(Status::Placing),
        };
        if !language.repos.contains(&place.repo) {
            return Some(Status::Off("not turned on in this repository"));
        }
        let ended = language.ended.get(&place.repo).map(|why| Status::Stopped(why.clone()));
        let counts = self.problems_count(pane.id);
        let runs = self.language_at(&place.repo).map(|at| match at {
            Doing::Ready if counts != [0; 2] => Status::Finds(counts),
            at => Status::Runs(at.clone()),
        });
        Some(runs.or(ended).unwrap_or(Status::Off("not running")))
    }

    /// True if a server may be asked of viewer `pane`'s text.
    pub fn language_reads(&self, pane: PaneId) -> bool {
        // A diff that is not checked out too: the card says so.
        let diff = || self.viewer(pane).is_some_and(|view| view.diff && view.caret.is_some());
        let away = || diff() && self.file_path(pane).is_some_and(|path| typescript(&path));
        self.features.on(Feature::Language) && (self.language_file(pane).is_some() || away())
    }

    /// True if ⌃- goes back from a definition: the user is in a viewer one led to.
    pub fn language_back(&self) -> bool {
        self.way_back(false).is_some()
    }

    /// The last definition that led to the viewer the user is in, from elsewhere than its caret; `across`: from
    /// another file, those within one being vim's own jumps.
    fn way_back(&self, across: bool) -> Option<usize> {
        let here = self.keyboard_viewer()?;
        let caret = self.caret_place(here);
        let leads = |came: &Came| {
            let within = came.within();
            came.to.0 == here
                && self.on_file(here, &came.to.1)
                && !(within && (across || caret == Some([came.spot.line, came.spot.column])))
        };
        self.language.came.iter().rposition(leads)
    }

    fn way_go(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let came = self.language.came.drain(at..).next();
        if let Some(Came { from, diff, spot, .. }) = came
            && !(diff && self.diff_return(from, &spot.file, effects))
        {
            self.spot_go(from, spot, effects);
        }
    }

    /// Back to diff `pane`, its caret as it was left; the code view's opens again. False: it is on `file` no more.
    fn diff_return(&mut self, pane: PaneId, file: &str, effects: &mut Vec<Effect>) -> bool {
        if !self.viewer(pane).is_some_and(|view| view.diff) || self.file_path(pane).as_deref() != Some(file) {
            return false;
        }
        if pane != RAIL {
            self.focus(pane, effects);
            return true;
        }
        self.code_return(effects)
    }

    /// Vim's ⌃O: back to the other file its definition was asked in, from the line it led to, or with no jump
    /// left (`spent`).
    pub(super) fn language_return(&mut self, spent: bool, effects: &mut Vec<Effect>) -> bool {
        let line = self.keyboard_viewer().and_then(|pane| self.caret_place(pane)).map(|[line, _]| line);
        // One gone to since within the file is vim's to undo first.
        let back = self.way_back(spent).filter(|at| {
            let came = &self.language.came[*at];
            spent || !came.within() && line == Some(came.to.2)
        });
        back.map(|at| self.way_go(at, effects)).is_some()
    }

    /// The line and byte of viewer `pane`'s caret.
    fn caret_place(&self, pane: PaneId) -> Option<[u32; 2]> {
        let head = self.viewer(pane)?.caret.as_ref()?.head;
        Some(place(&self.doc(pane)?.buffer, head).map(|n| n as u32))
    }

    /// Viewer `pane` is on `file`, not its diff: read, or still to be.
    fn on_file(&self, pane: PaneId, file: &str) -> bool {
        self.viewer(pane).is_some_and(|view| match &view.file {
            _ if view.diff => false,
            Some(real) => real == file,
            None => self.pane(pane).is_some_and(|open| open.kind == Kind::File { path: file.to_string() }),
        })
    }

    /// `action` is where a definition the user asked for in the code view is, or the list of its uses: the keyboard
    /// goes there, as they asked.
    pub(super) fn code_leads(&self, action: &Action) -> bool {
        let ask = match action {
            Action::Language(Step::Found { ask, said: Ok(Some(_)) }) => ask,
            Action::Language(Step::Referred { ask, said: Ok(found) }) if !found.is_empty() => ask,
            _ => return false,
        };
        let asked = |hover: &Hover| hover.pane == RAIL && hover.ask == *ask && hover.shows == Shows::Waiting;
        self.language.hover.as_ref().is_some_and(asked)
    }

    /// Where `hover` was asked, and the name there.
    pub(super) fn asked_at(&self, hover: &Hover) -> Option<(Asked, String)> {
        let buffer = self.language_buffer(&hover.file)?;
        let [line, column] = place(buffer, hover.byte());
        let (before, after) = buffer.line(line).split_at_checked(column)?;
        let rest = after.find(|c| !names(c)).unwrap_or(after.len());
        let word = format!("{}{}", &before[name_start(before)..], &after[..rest]);
        let spot = Spot { file: hover.file.clone(), line: line as u32, column: column as u32, utf16: false };
        Some((Asked { pane: hover.pane, diff: hover.diff, spot }, word))
    }

    /// It needs nothing of `from`'s file: that may be closed by now.
    pub(super) fn definition_go(&mut self, from: Asked, to: Spot, effects: &mut Vec<Effect>) {
        let Asked { pane: from, diff, spot } = from;
        let (file, line) = (to.file.clone(), to.line);
        // The file opens among the panes.
        if from == RAIL {
            self.code_leave(effects);
        }
        let Some(pane) = self.spot_go(from, to, effects) else { return };
        // Zen follows: the user asked, though the answer is a server's.
        if let Some(zen) = self.zen.as_mut().filter(|zen| zen.pane == from || from == RAIL) {
            zen.pane = pane;
        }
        let mut came = std::mem::take(&mut self.language.came);
        came.retain(|came| self.viewers.contains_key(&came.to.0));
        came.push(Came { from, diff, spot, to: (pane, file, line) });
        if came.len() > WAYS {
            came.remove(0);
        }
        self.language.came = came;
    }

    /// The keyboard and the caret to `spot`: in `pane` if it shows that file, else in a viewer of it in the
    /// same tab, else in one opened as a pane tab in the focused one's place.
    fn spot_go(&mut self, pane: PaneId, spot: Spot, effects: &mut Vec<Effect>) -> Option<PaneId> {
        // From the code view it may be no viewer, or none.
        let here = self.focused;
        let tab = Some(self.tabs[self.active].id);
        let near = |id: &PaneId| self.on_file(*id, &spot.file) && self.tab_of(*id) == tab;
        let id = match std::iter::once(pane).chain(self.viewers.keys().copied()).find(near) {
            Some(id) => {
                self.focus(id, effects);
                id
            }
            None => {
                // Over a file, never a terminal: beside that; in an empty pane, there.
                let empty = here.and_then(|id| self.pane(id)).is_some_and(|pane| pane.kind == Kind::Empty);
                let over = here.filter(|id| self.is_file_pane(*id));
                self.open_file(spot.file.clone(), Axis::Right, over, false, None, !empty, effects);
                self.keyboard_viewer().filter(|id| Some(*id) != here)?
            }
        };
        self.language.landing = Some((id, spot));
        self.settle_spot(here, effects);
        Some(id)
    }

    /// The caret to where `spot_go` led, once that file is read, unless the user is elsewhere by then. `from`:
    /// the viewer it is gone to from.
    fn settle_spot(&mut self, from: Option<PaneId>, effects: &mut Vec<Effect>) {
        let Some((pane, spot)) = self.language.landing.take() else { return };
        if self.keyboard_viewer() != Some(pane) || !self.on_file(pane, &spot.file) {
            return;
        }
        let read = self.viewer(pane).is_some_and(Viewer::types);
        let Some(head) = self.doc(pane).filter(|_| read).map(|doc| spot.byte(&doc.buffer)) else {
            self.language.landing = Some((pane, spot));
            return;
        };
        // In one file it is vim's jump; ⌃O comes back from another by `language_return`.
        match from == Some(pane) {
            true => self.vim_goes(pane, Some(head)),
            false => self.vim_escape(pane),
        }
        self.caret_go(pane, spot.line, Some(head), effects);
    }

    /// Viewer `pane`'s rows were measured and its caret followed: the hover stays with it.
    pub(super) fn hover_follows(&mut self, pane: PaneId) {
        let top = self.viewer(pane).map(|view| view.top);
        if let Some((hover, top)) = self.language.hover.as_mut().filter(|hover| hover.pane == pane).zip(top) {
            hover.at.2 = top;
        }
    }

    /// Where viewer `pane` is.
    pub(super) fn hover_at(&self, pane: PaneId) -> Option<At> {
        let view = self.viewer(pane)?;
        Some((self.doc(pane)?.revision(), view.caret.as_ref()?.head, view.top))
    }

    /// Asks `want` of the word at the caret, brought into sight: `settle_language` takes it on from here.
    pub(super) fn hover_ask(&mut self, want: Want, effects: &mut Vec<Effect>) {
        let completes = want == Want::Completion;
        let Some(pane) = self.keyboard_viewer().filter(|pane| !completes || self.completes(*pane)) else { return };
        let (diff, before) = self.viewer(pane).map_or((false, false), |view| (view.diff, view.before));
        let clear = self.viewer_clear(pane);
        let Some((view, doc)) = self.view_doc(pane) else { return };
        let top = view.follow_caret(&doc.buffer, clear);
        effects.extend(top.map(|top| Effect::ViewerScroll { pane, top }));
        let file = if diff { self.file_path(pane) } else { self.viewer(pane).and_then(|view| view.file.clone()) };
        let Some((at, file)) = self.hover_at(pane).zip(file) else { return };
        let shows = match &self.language.typescript {
            _ if !typescript(&file) => Shows::Unread,
            _ if diff && self.diff_away(pane) => Shows::Past(ELSEWHERE),
            _ if before => Shows::Past(BEFORE),
            _ if diff && want == Want::Rename => Shows::Past(DIFF),
            None => Shows::Setup,
            Some(_) => Shows::Placing,
        };
        // A diff's row is found in the file as it is now, read anew each time.
        let row = self.doc(pane).filter(|_| diff && shows == Shows::Placing).map(|doc| doc.buffer.line_of(at.1));
        let ask = if let Some(row) = row { self.after_ask(file.clone(), Some((pane, row as u32)), effects) } else { 0 };
        let word = self.word_at(pane).filter(|_| completes);
        self.language.hover =
            Some(Hover { pane, want, shows, ask, file, at, diff, now: None, word, moved: None, quiet: false });
    }

    /// Asks for `file` as it is now, and where diff row `row` is in it; the read's number.
    fn after_ask(&mut self, file: String, row: Option<(PaneId, u32)>, effects: &mut Vec<Effect>) -> u64 {
        self.language.asks += 1;
        effects.push(Effect::LanguageRead { read: self.language.asks, file, row });
        self.language.asks
    }

    /// `file` as it is now, and where the row asked about is in it: in its editor's text, unsaved too, if one is open.
    fn after_read(
        &mut self,
        read: u64,
        file: String,
        text: Option<String>,
        line: Option<u32>,
        effects: &mut Vec<Effect>,
    ) {
        let after = self.language.afters.entry(file.clone()).or_default();
        // Not one that comes after a later one's.
        if read >= after.read {
            after.read = read;
            if after.buffer.as_ref().map(Buffer::text) != text.as_deref() {
                (after.buffer, after.version) = (text.as_deref().map(Buffer::new), after.version + 1);
                // They are of the editor's text, where one has it open.
                if !self.buffers.contains_key(&file) {
                    self.language.problems.reread(&file);
                }
            }
        }
        let now = self.revision_now(&file);
        if let Some(uses) = self.language.uses.as_mut().filter(|uses| uses.asked == Some(read)) {
            // Its own read is no change of the text.
            uses.of.text = now;
            let Rests { pane, word, .. } = uses.of.clone();
            if let Some(byte) = self.byte_now(pane, word.start, &file, line) {
                self.uses_ask(byte, effects);
            }
        }
        let asked = |hover: &&Hover| hover.diff && hover.ask == read && hover.shows == Shows::Placing;
        let Some(hover) = self.language.hover.as_ref().filter(asked) else { return };
        let found = self.byte_now(hover.pane, hover.at.1, &file, line);
        let Some(hover) = self.language.hover.as_mut() else { return };
        match found {
            Some(_) => hover.now = found,
            None => hover.shows = Shows::Past(if line.is_none() { REMOVED } else { MOVED }),
        }
    }

    /// Byte `at` of diff `pane` in `file` as it is now, `line` of it being that row: none if it says something else there.
    fn byte_now(&self, pane: PaneId, at: usize, file: &str, line: Option<u32>) -> Option<usize> {
        let (diff, line) = (&self.doc(pane)?.buffer, line? as usize);
        let (row, now) = (diff.line_of(at), self.language_buffer(file)?);
        Self::row_is(diff, row, now, line).then(|| now.line_start(line) + at - diff.line_start(row))
    }

    /// Diff row `row` of `shown` is `line` of `now`, the file as it is now.
    pub(super) fn row_is(shown: &Buffer, row: usize, now: &Buffer, line: usize) -> bool {
        line < now.lines() && now.line(line) == shown.line(row)
    }

    /// The word the one caret of viewer `pane` is in or at the end of, if a server that is ready reads it.
    fn rests(&self, pane: PaneId) -> Option<Rests> {
        let (view, file) = (self.viewer(pane)?, self.language_file(pane)?);
        if !self.language_ready(&file) || view.before {
            return None;
        }
        let caret = view.caret.as_ref().filter(|caret| caret.anchor == caret.head && caret.marked.is_none())?;
        if !view.cursors.is_empty() || self.viewer_visual(pane).is_some() {
            return None;
        }
        let (before, after) = self.doc(pane)?.buffer.text().split_at(caret.head);
        let on: usize = after.graphemes(true).take_while(|letter| letter.starts_with(names)).map(str::len).sum();
        let word = name_start(before)..caret.head + on;
        // Vim's block is on a character, not after one.
        let block = on == 0 && self.viewer_mode(pane).is_some_and(|mode| mode != crate::vim_edit::Mode::Insert);
        (!word.is_empty() && !block).then(|| Rests { pane, text: self.revision_now(&file), file, word })
    }

    /// What was lit goes once the caret or the text is elsewhere.
    fn settle_uses(&mut self, pane: Option<PaneId>) {
        let of = pane.and_then(|pane| self.rests(pane));
        if self.language.uses.as_ref().map(|uses| &uses.of) != of.as_ref() {
            self.language.uses =
                of.map(|of| Uses { of, since: None, asked: None, found: BTreeMap::new(), leads_asked: None, leads: 0 });
        }
    }

    /// The caret still is where it came, at `now`: once it has rested there for `REST_MS`, its word is asked about.
    pub(super) fn uses_rest(&mut self, now: u64, effects: &mut Vec<Effect>) {
        let Some(uses) = self.language.uses.as_mut().filter(|uses| uses.asked.is_none()) else { return };
        if now < uses.since.get_or_insert(now).saturating_add(REST_MS) {
            return;
        }
        let Rests { pane, file, word, .. } = uses.of.clone();
        if !self.viewer(pane).is_some_and(|view| view.diff) {
            return self.uses_ask(word.start, effects);
        }
        let Some(row) = self.doc(pane).map(|doc| doc.buffer.line_of(word.start) as u32) else { return };
        let read = self.after_ask(file, Some((pane, row)), effects);
        self.language.uses.iter_mut().for_each(|uses| uses.asked = Some(read));
    }

    /// Asks for the uses of what is at `byte` of the file as it is now.
    fn uses_ask(&mut self, byte: usize, effects: &mut Vec<Effect>) {
        let Language { uses: Some(uses), places, asks, .. } = &mut self.language else { return };
        let file = uses.of.file.clone();
        let Some(Some(Some(Place { repo, .. }))) = places.get(&file) else { return };
        *asks += 2;
        (uses.asked, uses.leads_asked) = (Some(*asks - 1), Some(*asks));
        for (ask, want) in [(*asks - 1, Want::Uses), (*asks, Want::Leads)] {
            effects.push(Effect::LanguageAsk { ask, want, repo: repo.clone(), file: file.clone(), byte });
        }
    }

    fn uses_found(&mut self, ask: u64, used: &[Use], utf16: bool) {
        let Some(uses) = self.language.uses.as_ref().filter(|uses| uses.asked == Some(ask)) else { return };
        let Some(buffer) = self.language_buffer(&uses.of.file) else { return };
        let mut found: BTreeMap<usize, Vec<Range<usize>>> = BTreeMap::new();
        for Use { line, columns } in used {
            // Not a minified one's: each use counts its line's characters from the start.
            let text = Some(buffer.line(*line)).filter(|text| text.len() <= LONGEST).unwrap_or_default();
            let [from, to] = columns.map(|at| text.floor_char_boundary(units_in(text, at, utf16)));
            let on = found.entry(*line).or_default();
            if from < to && !on.contains(&(from..to)) {
                on.push(from..to);
            }
        }
        // One alone is the word itself.
        if found.values().map(Vec::len).sum::<usize>() > 1
            && let Some(uses) = &mut self.language.uses
        {
            uses.found = found;
        }
    }

    /// The uses, of the word viewer `pane`'s caret rests on, that row `row` shows: bytes in it. `line`: the row's in
    /// the file, from 0; in a diff none for one removed.
    pub fn language_uses(&self, pane: PaneId, row: usize, line: Option<u32>) -> &[Range<usize>] {
        let found = || {
            let uses = self.language.uses.as_ref().filter(|uses| uses.of.pane == pane)?;
            let line = line? as usize;
            let found = uses.found.get(&line)?;
            // A diff's row may say what its file does no more.
            let (shown, now) = (&self.doc(pane)?.buffer, self.language_buffer(&uses.of.file)?);
            Self::row_is(shown, row, now, line).then_some(found.as_slice())
        };
        found().unwrap_or_default()
    }

    /// The word viewer `pane`'s caret rests on, if F12 leads elsewhere from it and row `row` shows it: its bytes in the
    /// row, and how many places it leads to.
    pub fn language_leads(&self, pane: PaneId, row: usize) -> Option<(Range<usize>, usize)> {
        let uses = self.language.uses.as_ref().filter(|uses| uses.of.pane == pane && uses.leads > 0)?;
        let (buffer, word) = (&self.doc(pane)?.buffer, &uses.of.word);
        let start = (buffer.line_of(word.start) == row).then(|| buffer.line_start(row))?;
        Some((word.start - start..word.end - start, uses.leads))
    }

    /// When `uses_rest` has something to do: at once, for a caret that just came.
    fn uses_due(&self) -> Option<u64> {
        let waits = self.language.uses.as_ref().filter(|uses| uses.asked.is_none())?;
        Some(waits.since.map_or(0, |since| since.saturating_add(REST_MS)))
    }

    /// When `Step::Rest` has: as `uses_due`, or a text just changed.
    fn rest_due(&self) -> Option<u64> {
        self.uses_due().into_iter().chain(self.language.problems.due()).min()
    }

    /// True if `Step::Rest` is to say it is `now`: looked at each time the shell wakes, a `Tick` being too seldom.
    pub fn language_rests(&self, now: u64) -> bool {
        self.rest_due().is_some_and(|at| at <= now)
    }

    /// Which text `file` has, as its server is to have it.
    pub fn revision_now(&self, file: &str) -> Option<Revision> {
        let after = || self.language.afters.get(file).map(After::revision);
        self.buffers.get(file).map(|doc| doc.revision()).or_else(after)
    }

    /// The offer `hover` listed as `item` was taken, `text` at byte `from`: what else it changes is asked.
    pub(super) fn addition_ask(
        &mut self,
        hover: Hover,
        from: usize,
        text: String,
        item: usize,
        effects: &mut Vec<Effect>,
    ) {
        let Some(repo) = self.language.on(&hover.file).map(|place| place.repo.clone()) else { return };
        effects.push(Effect::LanguageAdds { ask: hover.ask, item, repo, file: hover.file.clone() });
        self.adds(hover, from, text);
    }

    /// As `addition_ask`, of what its server said already.
    pub(super) fn addition_known(
        &mut self,
        hover: Hover,
        from: usize,
        text: String,
        edits: Vec<Edit>,
        effects: &mut Vec<Effect>,
    ) {
        let ask = hover.ask;
        if let Some(revision) = self.adds(hover, from, text) {
            self.addition_made(ask, revision, Ok(edits), effects);
        }
    }

    /// It typed `text`, from byte `from` of the file, whose revision is now this.
    fn adds(&mut self, hover: Hover, from: usize, text: String) -> Option<Revision> {
        let head = hover.byte();
        let Hover { pane, file, ask, .. } = hover;
        let revision = self.revision_now(&file)?;
        self.language.adds.push(Adds { ask, pane, file, head, version: revision.1, end: from + text.len(), text });
        Some(revision)
    }

    /// `file` changed: the words whose additions are asked for move with it; one no longer there, undone say, adds
    /// nothing.
    pub(super) fn additions_moved(&mut self, file: &str, splices: &[Splice]) {
        let Self { buffers, language, .. } = self;
        let Some(doc) = buffers.get(file) else { return };
        let shift = crate::caret::shift(splices, &doc.buffer);
        language.adds.retain_mut(|adds| {
            adds.end = if adds.file == file { shift(adds.end) } else { adds.end };
            adds.file != file || adds.reads(&doc.buffer)
        });
    }

    /// It changes this: with the word one undo step, or, typed on since, one of its own.
    fn addition_made(
        &mut self,
        ask: u64,
        revision: Revision,
        said: Result<Vec<Edit>, String>,
        effects: &mut Vec<Effect>,
    ) {
        let Some(at) = self.language.adds.iter().position(|adds| adds.ask == ask) else { return };
        let adds = self.language.adds.remove(at);
        let doc = self.buffers.get(&adds.file).filter(|doc| doc.revision() == revision && adds.reads(&doc.buffer));
        let Some(buffer) = doc.map(|doc| &doc.buffer) else { return };
        let edits = match said {
            Ok(edits) if edits.is_empty() => return,
            Ok(edits) => edits,
            Err(why) => return effects.push(adds.failed(&why)),
        };
        let read =
            |edit: Edit| (edit.from.byte(buffer)..edit.to.byte(buffer), crate::caret::pasted(buffer, &edit.text));
        let mut edits: Vec<_> = edits.into_iter().map(read).collect();
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        // Backwards, or one over another: no answer to trust.
        let backwards = edits.iter().any(|(range, _)| range.start > range.end);
        if backwards || edits.windows(2).any(|two| two[1].0.start < two[0].0.end) {
            return;
        }
        let with = (revision.1 == adds.version).then_some((adds.head, adds.end));
        let head = |m: &Self| m.hover_at(adds.pane).map(|at| at.1);
        let line = |m: &Self| m.doc(adds.pane).zip(head(m)).map_or(0, |(doc, head)| doc.buffer.line_of(head));
        let of = |hover: &Hover| !hover.diff && hover.file == adds.file;
        let was = self.language.hover.as_ref().filter(|hover| of(hover)).map(|_| line(self));
        self.text_added(&adds.file, edits, adds.pane, with, effects);
        // The list or card beside the word stays: its place is another now, not its word.
        let Some(was) = was else { return };
        let (at, word) = (self.hover_at(adds.pane), self.word_at(adds.pane));
        let more = line(self).saturating_sub(was) as u32;
        let Some((hover, at)) = self.language.hover.as_mut().filter(|hover| hover.pane == adds.pane).zip(at) else {
            return;
        };
        (hover.at, hover.word) = (at, hover.word.and(word));
        match &mut hover.shows {
            // Asked again: the answer would be of the places before.
            Shows::Waiting => hover.shows = Shows::Placing,
            Shows::Offers(offers) if offers.iter().any(|offer| !offer.edits.is_empty()) => hover.shows = Shows::Placing,
            Shows::Offers(offers) => {
                offers.iter_mut().filter_map(|offer| offer.from.as_mut()).for_each(|from| from.line += more);
            }
            _ => {}
        }
    }

    /// Diff `pane` was read again: its file may have another text.
    pub(super) fn after_stale(&mut self, pane: PaneId) {
        let file = self.diff_file(pane);
        if let Some(after) = file.and_then(|file| self.language.afters.get_mut(&file)) {
            after.fresh = false;
        }
    }

    /// Diff `pane` has other rows, or its other page: the hover was of those before.
    pub(super) fn hover_leaves(&mut self, pane: PaneId) {
        self.language.hover.take_if(|hover| hover.pane == pane);
        self.language.uses.take_if(|uses| uses.of.pane == pane);
    }

    /// After every step: each open file is placed, the servers are those the open files need, and the
    /// hover goes on to what it waits for, or goes with its place.
    pub(super) fn settle_language(&mut self, origin: Origin, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::Language) {
            self.language.places.clear();
            self.language.afters.clear();
            self.language.servers.clear();
            self.language.ended.clear();
            self.language.hover = None;
            self.language.uses = None;
            self.language.problems = Problems::default();
            self.language.stops = None;
            self.language.came.clear();
            self.language.landing = None;
            self.language.hint = None;
            self.settle_rename();
            return;
        }
        self.settle_spot(None, effects);
        self.settle_rename();
        // Its name is typed beside the caret.
        let naming = match &self.inline_input {
            Some(InlineInput::Rename { pane, .. }) => Some(*pane),
            _ => None,
        };
        let keyboard = self.keyboard_viewer().or(naming);
        // Under the sneak labels it stays: one of them is its question's.
        let sneaks = self.mode() == Mode::Sneak;
        let focused = self.focused;
        let keys = move |pane: PaneId| keyboard == Some(pane) || sneaks && (focused == Some(pane) || pane == RAIL);
        self.settle_stops(keys);
        let stays = |hover: &Hover| {
            let now = self.hover_at(hover.pane).filter(|_| keys(hover.pane))?;
            // Typed on, not moved within the word, nor the file read again.
            let typed = now.0.0 == hover.at.0.0 && now.0 != hover.at.0;
            let types = hover.word.is_none() || self.completes(hover.pane);
            // What a rename did stays as its files are saved.
            let saved = matches!(hover.shows, Shows::Said(_))
                && (now.0.1, now.1, now.2) == (hover.at.0.1, hover.at.1, hover.at.2);
            (types && (now == hover.at || saved || typed && self.word_goes_on(hover))).then_some(now)
        };
        match self.language.hover.as_ref().and_then(stays) {
            Some(now) => self.language.hover.iter_mut().for_each(|hover| hover.at = now),
            None => self.language.hover = None,
        }
        // With no server to run nothing is looked up.
        let named = self.language.typescript.is_some();
        let open: BTreeSet<String> =
            self.viewers.keys().filter(|_| named).filter_map(|pane| self.language_file(*pane)).collect();
        self.language.places.retain(|file, _| open.contains(file));
        for file in &open {
            if !self.language.places.contains_key(file) {
                self.language.places.insert(file.clone(), None);
                effects.push(Effect::LanguagePlace { file: file.clone() });
            }
        }
        // One a diff alone shows is read, for its server to have it open.
        let Self { buffers, language, .. } = self;
        language.afters.retain(|file, _| open.contains(file) && !buffers.contains_key(file));
        for file in &open {
            if self.buffers.contains_key(file) || self.language.on(file).is_none() {
                continue;
            }
            let after = self.language.afters.entry(file.clone()).or_default();
            if !std::mem::replace(&mut after.fresh, true) {
                self.after_ask(file.clone(), None, effects);
            }
        }
        if origin == Origin::User {
            self.language.entered = keyboard;
        }
        self.settle_servers(&open, keyboard);
        self.settle_hover(effects);
        self.settle_hint(keys, effects);
        // They stay lit under the labels.
        let lit = || self.language.uses.as_ref().map(|uses| uses.of.pane).filter(|_| sneaks);
        self.settle_uses(keyboard.or_else(lit));
        self.settle_problems(&open);
    }

    fn settle_servers(&mut self, open: &BTreeSet<String>, keyboard: Option<PaneId>) {
        let (now, front) = (self.now, keyboard.and_then(|id| self.language_file(id)));
        let language = &mut self.language;
        let needed: BTreeSet<String> =
            open.iter().filter_map(|file| language.on(file)).map(|place| place.repo.clone()).collect();
        let front = front.and_then(|file| Some(language.on(&file)?.repo.clone()));
        let (repos, servers) = (&language.repos, &mut language.servers);
        servers.retain_mut(|server| {
            server.idle = (!needed.contains(&server.repo)).then(|| server.idle.unwrap_or(now));
            repos.contains(&server.repo) && server.idle.is_none_or(|since| now.saturating_sub(since) < IDLE_MS)
        });
        // The one in use first; a new one only where the user went.
        let Some(repo) = front else { return };
        match servers.iter().position(|server| server.repo == repo) {
            Some(at) => servers[..=at].rotate_right(1),
            None if language.entered.is_some()
                && language.entered == keyboard
                && !language.ended.contains_key(&repo) =>
            {
                servers.insert(0, Server { repo, at: Doing::Starting, idle: None });
            }
            None => {}
        }
        servers.truncate(MOST);
    }

    /// The hover, from its place looked for to its question asked.
    fn settle_hover(&mut self, effects: &mut Vec<Effect>) {
        let Language { servers, ended, places, repos, hover: on_show, asks, .. } = &mut self.language;
        let Some(hover) = on_show else { return };
        let Some(Some(place)) = places.get(&hover.file) else { return };
        if !hover.placed() {
            return;
        }
        let served = |repo: &String| servers.iter().any(|server| server.repo == *repo);
        match &hover.shows {
            Shows::Placing | Shows::Trust { .. } => {}
            // Its repository was turned off: nobody answers, or stands by what was.
            Shows::Waiting | Shows::Offers(_) if !place.as_ref().is_some_and(|place| served(&place.repo)) => {
                return *on_show = None;
            }
            _ => return,
        }
        let Some(Place { repo, .. }) = place else { return hover.shows = Shows::NoRepo };
        if !repos.contains(repo) {
            return hover.shows = Shows::Trust { repo: repo.clone() };
        }
        *asks += 1;
        (hover.ask, hover.shows) = (*asks, Shows::Waiting);
        // One that ended starts again: the user asks.
        ended.remove(repo);
        if !served(repo) {
            servers.insert(0, Server { repo: repo.clone(), at: Doing::Starting, idle: None });
            servers.truncate(MOST);
        }
        let (repo, file, byte) = (repo.clone(), hover.file.clone(), hover.byte());
        effects.push(Effect::LanguageAsk { ask: hover.ask, want: hover.want, repo, file, byte });
    }

    #[cfg(test)]
    pub(super) fn language_on(&self, repo: &str) -> bool {
        self.language.repos.contains(repo)
    }

    /// The servers to run now, each with what it is to have open.
    pub fn language_wanted(&self) -> Vec<Wanted> {
        let Some(program) = &self.language.typescript else { return Vec::new() };
        let wanted = self.language.servers.iter().map(|server| {
            let (mut folders, mut files) = (BTreeSet::new(), BTreeMap::new());
            let afters = self.language.afters.iter().filter(|(_, after)| after.buffer.is_some());
            let afters = afters.map(|(file, after)| (file, after.revision()));
            // The editor's text over the file's.
            for (file, revision) in afters.chain(self.buffers.iter().map(|(file, doc)| (file, doc.revision()))) {
                if let Some(place) = self.language.on(file).filter(|place| place.repo == server.repo) {
                    folders.insert(place.checkout.clone());
                    files.insert(file.clone(), revision);
                }
            }
            Wanted { repo: server.repo.clone(), program: program.clone(), folders, files }
        });
        wanted.collect()
    }

    /// When the first server with no file open ends, or the caret or a text has rested.
    pub(super) fn language_ends(&self) -> Option<u64> {
        let idle = self.language.servers.iter().filter_map(|server| Some(server.idle?.saturating_add(IDLE_MS)));
        idle.chain(self.rest_due()).min()
    }

    /// An open file's text, saved or not; one a diff alone shows, as it was read.
    pub fn language_text(&self, file: &str) -> Option<&str> {
        self.language_buffer(file).map(Buffer::text)
    }

    /// The files open to edit.
    pub fn texts_open(&self) -> impl Iterator<Item = &str> {
        self.buffers.keys().map(String::as_str)
    }

    pub(super) fn language_buffer(&self, file: &str) -> Option<&Buffer> {
        let after = || self.language.afters.get(file)?.buffer.as_ref();
        self.buffers.get(file).map(|doc| &doc.buffer).or_else(after)
    }
}

#[cfg(test)]
mod tests {
    use super::super::problems::Level;
    use super::super::references::Row;
    use super::super::rename::Changed;
    use super::*;
    use crate::inline_input::InlineInput;
    use crate::layout::Axis;
    use crate::viewer::Read;

    const APP: &str = "/code/app";

    /// The settings name a server, and `repos` are turned on.
    fn with(repos: &[&str]) -> Model {
        let mut m = Model::default();
        let set = serde_json::json!({
            "editor": { "language_servers": { "typescript": "/ts7/tsc" } },
            "language_repos": repos,
        });
        m.update(Action::SettingsRead { text: set.to_string(), written: false }.sent_by(Origin::System));
        m
    }

    /// `file` open, read, with the caret at its start; what its last step asked.
    fn open(m: &mut Model, file: &str) -> (PaneId, Vec<Effect>) {
        let (path, axis) = (file.to_string(), Axis::Right);
        m.update(Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false });
        let pane = m.focused.unwrap();
        let read = Read::Shown { lines: 2 };
        m.update(Action::ViewerRead { pane, path: file.into(), read }.sent_by(Origin::System));
        (pane, read_text(m, pane, file, "let a\nlet b\n", 1))
    }

    fn read_text(m: &mut Model, pane: PaneId, file: &str, text: &str, stamp: u64) -> Vec<Effect> {
        let (path, file, text) = (file.to_string(), file.into(), text.into());
        m.update(Action::ViewerText { pane, path, file, text, stamp: Some([stamp, 2, 3]) }.sent_by(Origin::System))
    }

    fn step(m: &mut Model, step: Step, origin: Origin) -> Vec<Effect> {
        m.update(Action::Language(step).sent_by(origin))
    }

    fn placed(m: &mut Model, file: &str, repo: &str, checkout: &str) -> Vec<Effect> {
        let place = Some(Place { repo: repo.into(), checkout: checkout.into() });
        step(m, Step::Placed { file: file.into(), place }, Origin::System)
    }

    fn key(m: &mut Model, key: &str, origin: Origin) -> Vec<Effect> {
        m.update(Action::ViewerKey { key: key.into() }.sent_by(origin))
    }

    fn shows(m: &Model) -> Option<&Shows> {
        m.language_hover().map(|hover| &hover.shows)
    }

    fn repos(m: &Model) -> Vec<String> {
        m.language_wanted().into_iter().map(|wanted| wanted.repo).collect()
    }

    #[test]
    fn a_server_starts_only_where_the_user_turned_it_on() {
        let mut m = with(&[]);
        let file = "/code/app/a.ts";
        let (_, asked) = open(&mut m, file);
        assert!(asked.contains(&Effect::LanguagePlace { file: file.into() }));
        placed(&mut m, file, APP, APP);
        assert_eq!(repos(&m), [""; 0]);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Trust { repo: APP.into() }));
        // Nobody else's word or key turns it on.
        for origin in [Origin::Socket, Origin::System] {
            for effects in [step(&mut m, Step::TurnOn, origin), key(&mut m, "enter", origin)] {
                assert!(effects.is_empty(), "{origin:?}: {effects:?}");
            }
            assert_eq!((repos(&m).len(), shows(&m)), (0, Some(&Shows::Trust { repo: APP.into() })), "{origin:?}");
        }
        // The labels over it, one of them its own, leave it be.
        for labels in [Action::SneakEnter { targets: Vec::new() }, Action::LeaveSneak] {
            m.update(labels.sent_by(Origin::User));
            assert_eq!(shows(&m), Some(&Shows::Trust { repo: APP.into() }));
        }
        let effects = key(&mut m, "enter", Origin::User);
        assert!(effects.contains(&Effect::SaveLanguageRepo { repo: APP.into() }));
        let ask = Effect::LanguageAsk { ask: 1, want: Want::Hover, repo: APP.into(), file: file.into(), byte: 0 };
        assert!(effects.contains(&ask), "{effects:?}");
        assert_eq!((shows(&m), repos(&m)), (Some(&Shows::Waiting), vec![APP.to_string()]));
        // Taken out of the settings, it ends.
        let set = r#"{"editor": {"language_servers": {"typescript": "/ts7/tsc"}}}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        assert_eq!(repos(&m), [""; 0]);
    }

    #[test]
    fn an_answer_shows_until_the_caret_or_the_text_is_elsewhere() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        open(&mut m, file);
        placed(&mut m, file, APP, APP);
        let answer = |m: &mut Model, ask| {
            step(m, Step::Answer { ask, said: Ok(Some("let a: any".into())) }, Origin::System);
        };
        key(&mut m, "cmd-y", Origin::User);
        answer(&mut m, 9);
        assert_eq!(shows(&m), Some(&Shows::Waiting), "another question's");
        answer(&mut m, 1);
        assert_eq!(shows(&m), Some(&Shows::Text("let a: any".into())));
        key(&mut m, "escape", Origin::User);
        assert_eq!(shows(&m), None);
        for leaves in ["right", "backspace"] {
            key(&mut m, "cmd-y", Origin::User);
            assert_eq!(shows(&m), Some(&Shows::Waiting));
            key(&mut m, leaves, Origin::User);
            assert_eq!(shows(&m), None, "{leaves}");
        }
        answer(&mut m, 3);
        assert_eq!(shows(&m), None, "too late");
    }

    #[test]
    fn what_stands_in_the_way_is_said() {
        let mut m = Model::default();
        open(&mut m, "/code/app/a.ts");
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Setup));
        let mut m = with(&[APP]);
        open(&mut m, "/code/app/a.py");
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Unread));
        let file = "/tmp/a.ts";
        open(&mut m, file);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Placing));
        step(&mut m, Step::Placed { file: file.into(), place: None }, Origin::System);
        assert_eq!(shows(&m), Some(&Shows::NoRepo));
    }

    #[test]
    fn one_that_ended_starts_again_only_when_asked() {
        let mut m = with(&[APP, "/code/b", "/code/c"]);
        let file = "/code/app/a.ts";
        open(&mut m, file);
        placed(&mut m, file, APP, APP);
        key(&mut m, "cmd-y", Origin::User);
        step(&mut m, Step::Ended { repo: APP.into(), why: "no such file".into() }, Origin::System);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Failed("no such file".into())), 0));
        key(&mut m, "escape", Origin::User);
        assert_eq!(repos(&m).len(), 0);
        // Two others used since do not make it forgotten.
        let pane = m.focused.unwrap();
        for repo in ["/code/b", "/code/c"] {
            open(&mut m, &format!("{repo}/x.ts"));
            placed(&mut m, &format!("{repo}/x.ts"), repo, repo);
        }
        m.update(Action::Focus { pane });
        assert_eq!(repos(&m), ["/code/c", "/code/b"]);
        for pane in m.viewers.keys().copied().filter(|id| *id != pane).collect::<Vec<_>>() {
            m.update(Action::Close { pane: Some(pane) });
        }
        m.update(Action::Tick { now: IDLE_MS }.sent_by(Origin::System));
        assert_eq!(repos(&m), [""; 0]);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Waiting), 1));
    }

    #[test]
    fn the_status_is_of_the_file_in_front_and_what_stands_in_its_servers_way() {
        let says = |m: &Model| m.language_status().map(|status| (status.text(), status.starts()));
        let said = |text: &str, starts: bool| Some((text.to_string(), starts));
        let mut m = Model::default();
        open(&mut m, "/code/app/a.ts");
        assert_eq!(says(&m), said("TypeScript: off", true), "none is named");
        let mut m = with(&[]);
        let file = "/code/app/a.ts";
        let (path, axis) = ("/code/app/none.ts".to_string(), Axis::Right);
        m.update(Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false });
        assert_eq!(m.language_status(), Some(Status::Placing), "nor while it is read");
        let (pane, path) = (m.focused.unwrap(), "/code/app/none.ts".to_string());
        m.update(Action::ViewerRead { pane, path, read: Read::Missing }.sent_by(Origin::System));
        assert_eq!(says(&m), None, "none to read");
        open(&mut m, file);
        assert_eq!(says(&m), said("TypeScript", false), "never gone while it is placed");
        placed(&mut m, file, APP, APP);
        assert_eq!(m.language_status(), Some(Status::Off("not turned on in this repository")));
        key(&mut m, "cmd-y", Origin::User);
        step(&mut m, Step::TurnOn, Origin::User);
        assert_eq!(says(&m), said("TypeScript: starting…", false));
        let at = |m: &mut Model, at: Doing| step(m, Step::At { repo: APP.into(), at }, Origin::System);
        at(&mut m, Doing::Working("Indexing".into()));
        assert_eq!(says(&m), said("TypeScript: Indexing", false));
        at(&mut m, Doing::Ready);
        assert_eq!(says(&m), said("TypeScript", false));
        // One no server reads says nothing.
        open(&mut m, "/code/app/a.md");
        assert_eq!(says(&m), None);
        open(&mut m, "/code/app/b.ts");
        placed(&mut m, "/code/app/b.ts", APP, APP);
        step(&mut m, Step::Ended { repo: APP.into(), why: "it was killed".into() }, Origin::System);
        assert_eq!(m.language_status(), Some(Status::Stopped("it was killed".into())));
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(says(&m), said("TypeScript: starting…", false), "asked, it starts anew");
        let features = crate::features::Features::all().with(Feature::Language, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(says(&m), None, "the flag off");
    }

    #[test]
    fn the_status_bars_click_asks_wherever_the_keyboard_is() {
        let mut m = with(&[]);
        let file = "/code/app/a.ts";
        let (pane, _) = open(&mut m, file);
        placed(&mut m, file, APP, APP);
        let asks = Shows::Trust { repo: APP.into() };
        // In the sidebar's list: the file takes the keyboard back.
        m.update(Action::ToggleSection { section: crate::Section::Tasks }.sent_by(Origin::User));
        assert_eq!(m.mode(), Mode::List);
        m.update(Action::Focus { pane: m.status_pane().unwrap().id }.sent_by(Origin::User));
        step(&mut m, Step::Start, Origin::User);
        assert_eq!((m.keyboard_viewer(), shows(&m)), (Some(pane), Some(&asks)));
        // Over a card on show, by its sneak label: asked anew, not closed.
        step(&mut m, Step::Start, Origin::User);
        assert_eq!(shows(&m), Some(&asks));
        key(&mut m, "escape", Origin::User);
        step(&mut m, Step::Start, Origin::Socket);
        assert_eq!(shows(&m), None, "never a client's");
    }

    #[test]
    fn one_server_reads_a_repositorys_worktrees_and_two_run_at_most() {
        let mut m = with(&[APP, "/code/b", "/code/c"]);
        let mut panes = Vec::new();
        for (file, repo, checkout) in
            [("/code/app/a.ts", APP, APP), ("/trees/x/a.ts", APP, "/trees/x"), ("/code/b/b.ts", "/code/b", "/code/b")]
        {
            panes.push(open(&mut m, file).0);
            placed(&mut m, file, repo, checkout);
        }
        assert_eq!(repos(&m), ["/code/b", APP], "the one in use first");
        assert_eq!(m.language_wanted()[1].folders, BTreeSet::from([APP.into(), "/trees/x".into()]));
        assert_eq!(m.language_wanted()[1].files.len(), 2);
        panes.push(open(&mut m, "/code/c/c.ts").0);
        placed(&mut m, "/code/c/c.ts", "/code/c", "/code/c");
        assert_eq!(repos(&m), ["/code/c", "/code/b"]);
        // No file of its open: it runs on a while.
        m.update(Action::Close { pane: Some(panes[3]) });
        let tick = |m: &mut Model, now| drop(m.update(Action::Tick { now }.sent_by(Origin::System)));
        m.update(Action::Focus { pane: panes[2] });
        assert_eq!(repos(&m), ["/code/b", "/code/c"]);
        assert_eq!(m.language_ends(), Some(IDLE_MS));
        assert!(m.next_due().is_some_and(|at| at <= IDLE_MS) && m.due(IDLE_MS), "the shell wakes for it");
        tick(&mut m, IDLE_MS - 1);
        assert_eq!(repos(&m), ["/code/b", "/code/c"]);
        tick(&mut m, IDLE_MS);
        assert_eq!(repos(&m), ["/code/b"], "time starts none in its place");
        m.update(Action::Focus { pane: panes[0] });
        assert_eq!(repos(&m), [APP, "/code/b"]);
    }

    #[test]
    fn a_client_that_opens_a_file_starts_none() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        let open = |tab| Action::OpenFile {
            path: file.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab,
        };
        m.update(open(false).sent_by(Origin::Socket));
        let pane = m.viewers.keys().next().copied().unwrap();
        let read = Read::Shown { lines: 1 };
        m.update(Action::ViewerRead { pane, path: file.into(), read }.sent_by(Origin::System));
        read_text(&mut m, pane, file, "let a\n", 1);
        placed(&mut m, file, APP, APP);
        assert_eq!(repos(&m), [""; 0]);
        m.update(Action::Focus { pane });
        assert_eq!(repos(&m), [APP], "the user goes there");
    }

    #[test]
    fn a_file_read_again_is_a_new_text() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        let (pane, _) = open(&mut m, file);
        placed(&mut m, file, APP, APP);
        let was = m.language_wanted();
        key(&mut m, "cmd-y", Origin::User);
        read_text(&mut m, pane, file, "let c\nlet d\n", 2);
        assert_eq!(m.language_text(file), Some("let c\nlet d\n"));
        assert_ne!(m.language_wanted(), was);
        assert_eq!(shows(&m), None);
    }

    const DIFFED: &str = "/code/app/a.ts";

    /// A diff of `DIFFED`, its caret on row 1: a line removed; row 2 is in its place.
    fn diffed(m: &mut Model) -> PaneId {
        m.update(Action::OpenDiff { path: DIFFED.into(), beside: None });
        let pane = m.focused.unwrap();
        diff_rows(m, pane, "let a\nlet old\nlet b");
        pane
    }

    fn diff_rows(m: &mut Model, pane: PaneId, text: &str) {
        let (hunks, ends, folds, moved) = (vec![1], vec![2], Vec::new(), Vec::new());
        let read = Read::Diff { rows: 3, hunks, ends, added: 1, removed: 1, cut: false, gone: false, folds, moved };
        m.update(Action::ViewerRead { pane, path: DIFFED.into(), read }.sent_by(Origin::System));
        let (path, file, text) = (DIFFED.to_string(), DIFFED.into(), text.into());
        m.update(Action::ViewerText { pane, path, file, text, stamp: None }.sent_by(Origin::System));
    }

    /// The shell's answer to a `LanguageRead`.
    fn after(m: &mut Model, text: &str, line: Option<u32>) -> Vec<Effect> {
        answers(m, Some(text), line)
    }

    fn answers(m: &mut Model, text: Option<&str>, line: Option<u32>) -> Vec<Effect> {
        let (read, text) = (m.language.asks, text.map(str::to_string));
        step(m, Step::Read { read, file: DIFFED.into(), text, line }, Origin::System)
    }

    #[test]
    fn a_diffs_word_is_explained_as_the_file_is_now() {
        let mut m = with(&[APP]);
        let pane = diffed(&mut m);
        let read = |effects: &[Effect], row| {
            effects.iter().any(|effect| matches!(effect, Effect::LanguageRead { row: of, .. } if *of == row))
        };
        let effects = placed(&mut m, DIFFED, APP, APP);
        assert!(read(&effects, None), "for its server to have it open: {effects:?}");
        assert_eq!((repos(&m), m.language_wanted()[0].files.len()), (vec![APP.to_string()], 0));
        after(&mut m, "// new\nlet a\nlet b\n", None);
        assert_eq!(m.language_text(DIFFED), Some("// new\nlet a\nlet b\n"));
        assert_eq!(m.language_wanted()[0].files.keys().collect::<Vec<_>>(), [DIFFED]);
        assert_eq!(m.language_status().map(|status| status.text()).as_deref(), Some("TypeScript: starting…"));
        // vim's `gh`, `K` and ⌘Y, on the line in the place of the one removed.
        for keys in [&["j", "w", "g", "h"][..], &["K"], &["cmd-y"]] {
            let effects: Vec<Effect> = keys.iter().flat_map(|name| key(&mut m, name, Origin::User)).collect();
            assert!(read(&effects, Some((pane, 2))), "{keys:?}: {effects:?}");
            let asked = after(&mut m, "// new\r\nlet a\r\nlet b\r\n", Some(2));
            let at = |effect: &Effect| matches!(effect, Effect::LanguageAsk { file, byte: 19, .. } if file == DIFFED);
            assert!(asked.iter().any(at), "{keys:?}: {asked:?}");
            assert_eq!(shows(&m), Some(&Shows::Waiting));
            key(&mut m, "escape", Origin::User);
            assert_eq!(shows(&m), None);
        }
        // Nor by a client.
        for name in ["cmd-y", "K"] {
            key(&mut m, name, Origin::Socket);
            assert_eq!(shows(&m), None, "{name}");
        }
        // Other rows under it: it goes.
        key(&mut m, "cmd-y", Origin::User);
        diff_rows(&mut m, pane, "let a\nlet old\nlet c");
        assert_eq!(shows(&m), None);
        m.update(Action::Close { pane: Some(pane) });
        assert_eq!(m.language_text(DIFFED), None, "let go with its diff");
    }

    /// The server's answer: `b`, on line 1 of `file`.
    fn leads(m: &mut Model, file: &str) -> Vec<Effect> {
        let (ask, spot) = (m.language.asks, Spot { file: file.into(), line: 1, column: 4, utf16: true });
        step(m, Step::Found { ask, said: Ok(Some(spot)) }, Origin::System)
    }

    #[test]
    fn a_diffs_definition_opens_the_file_and_comes_back_to_the_diffs_line() {
        let mut m = vim(APP);
        let diff = diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        for name in ["j", "f12"] {
            key(&mut m, name, Origin::Socket);
        }
        assert_eq!(shows(&m), None, "a client's");
        // Another file, then the diff's own: each opens itself, not a diff.
        for (at, (file, names)) in [("/code/app/b.ts", &["g", "d"][..]), (DIFFED, &["f12"])].into_iter().enumerate() {
            names.iter().for_each(|name| drop(key(&mut m, name, Origin::User)));
            let asked = after(&mut m, "let a\nlet b\n", Some(1));
            assert!(asked.iter().any(|e| matches!(e, Effect::LanguageAsk { want: Want::Definition, byte: 6, .. })));
            leads(&mut m, file);
            let to = m.focused.unwrap();
            assert_ne!(to, diff);
            m.update(Action::ViewerRead { pane: to, path: file.into(), read: Read::Shown { lines: 2 } });
            read_text(&mut m, to, file, "let a\nlet b\n", 1);
            assert_eq!(head(&m), (to, 10));
            assert!(m.language_back());
            if at == 0 {
                step(&mut m, Step::Back, Origin::User);
            } else {
                key(&mut m, "ctrl-o", Origin::User);
            }
            assert_eq!(head(&m), (diff, 14), "{file}");
        }
        // Its diff closed meanwhile: to that line of the file.
        key(&mut m, "f12", Origin::User);
        after(&mut m, "let a\nlet b\n", Some(1));
        leads(&mut m, "/code/app/b.ts");
        m.update(Action::Close { pane: Some(diff) });
        step(&mut m, Step::Back, Origin::User);
        assert_eq!(m.file_path(m.focused.unwrap()).as_deref(), Some(DIFFED));
        assert_eq!(head(&m).1, 6);
    }

    #[test]
    fn a_diffs_line_that_is_not_in_the_file_now_is_not_asked_of() {
        let mut m = with(&[APP]);
        let pane = diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        let now = "let a\nlet b\n";
        // Removed; another line there now; past its end; gone.
        for (text, line) in [(Some(now), None), (Some(now), Some(1)), (Some(now), Some(7)), (None, Some(0))] {
            key(&mut m, "cmd-y", Origin::User);
            let effects = answers(&mut m, text, line);
            assert!(!effects.iter().any(|effect| matches!(effect, Effect::LanguageAsk { .. })), "{line:?}");
            let why = if line.is_none() { REMOVED } else { MOVED };
            assert_eq!(shows(&m), Some(&Shows::Past(why)), "{line:?}");
            key(&mut m, "escape", Origin::User);
        }
        // Its page as it was.
        for name in ["g", "b", "cmd-y"] {
            key(&mut m, name, Origin::User);
        }
        assert_eq!(shows(&m), Some(&Shows::Past(BEFORE)));
        for name in ["g", "b"] {
            key(&mut m, name, Origin::User);
        }
        assert_eq!(shows(&m), None, "not said of its other page");
        // A change that ends at a commit not checked out.
        let base = crate::review::Base { root: APP.into(), head: Some("a".repeat(40)), ..Default::default() };
        m.viewers.get_mut(&pane).unwrap().base = Some(base);
        key(&mut m, "escape", Origin::User);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!((shows(&m), m.language_status()), (Some(&Shows::Past(ELSEWHERE)), None));
        assert!(m.language_reads(pane), "a ⌘-click says so too");
    }

    #[test]
    fn a_diffs_hover_takes_its_own_read_alone_and_its_file_is_read_again_with_its_rows() {
        let mut m = with(&[APP]);
        let pane = diffed(&mut m);
        let reads = |effects: &[Effect]| -> Vec<u64> {
            let read = |effect: &Effect| match effect {
                Effect::LanguageRead { read, .. } => Some(*read),
                _ => None,
            };
            effects.iter().filter_map(read).collect()
        };
        let first = reads(&placed(&mut m, DIFFED, APP, APP))[0];
        key(&mut m, "k", Origin::User);
        let asked = reads(&key(&mut m, "cmd-y", Origin::User))[0];
        let answer = |m: &mut Model, read, text: &str, line| {
            step(m, Step::Read { read, file: DIFFED.into(), text: Some(text.into()), line }, Origin::System);
        };
        answer(&mut m, first, "old", None);
        assert_eq!(shows(&m), Some(&Shows::Placing), "the file's own first read");
        answer(&mut m, asked, "let a\nlet b\n", Some(0));
        assert_eq!(shows(&m), Some(&Shows::Waiting));
        answer(&mut m, first, "old", None);
        assert_eq!(m.language_text(DIFFED), Some("let a\nlet b\n"), "one that comes late");
        let (path, file, text) = (DIFFED.to_string(), DIFFED.into(), "let a\nlet old\nlet c".into());
        let rows = Action::ViewerText { pane, path, file, text, stamp: None };
        assert_eq!(reads(&m.update(rows.clone().sent_by(Origin::System))).len(), 1);
        assert_eq!(reads(&m.update(rows.sent_by(Origin::System))).len(), 1, "a staged change's same rows");
    }

    #[test]
    fn a_diff_asks_before_a_server_starts_and_reads_its_editors_unsaved_text() {
        let mut m = with(&[]);
        let pane = diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        key(&mut m, "k", Origin::User);
        key(&mut m, "cmd-y", Origin::User);
        after(&mut m, "let a\nlet b\n", Some(0));
        assert_eq!(shows(&m), Some(&Shows::Trust { repo: APP.into() }));
        key(&mut m, "enter", Origin::Socket);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Trust { repo: APP.into() }), 0), "a client's");
        let effects = key(&mut m, "enter", Origin::User);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::LanguageAsk { byte: 0, .. })), "{effects:?}");
        assert_eq!(m.language_text(DIFFED), Some("let a\nlet b\n"), "the shell drops a question of no text");
        // Typed in beside, not saved: the first line is another there.
        open(&mut m, DIFFED);
        typed(&mut m, "x");
        let typed = m.language_text(DIFFED).unwrap().to_string();
        assert!(typed.starts_with("xlet a"), "{typed}");
        m.update(Action::Focus { pane });
        key(&mut m, "cmd-y", Origin::User);
        after(&mut m, "let a\nlet b\n", Some(0));
        assert_eq!((shows(&m), m.language_text(DIFFED)), (Some(&Shows::Past(MOVED)), Some(typed.as_str())));
    }

    #[test]
    fn enter_ends_a_search_and_turns_nothing_on() {
        let mut m = Model::default();
        let set = r#"{"editor": {"vim": true, "language_servers": {"typescript": "/ts7/tsc"}}}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        open(&mut m, "/code/app/a.ts");
        placed(&mut m, "/code/app/a.ts", APP, APP);
        key(&mut m, "K", Origin::User);
        for keys in [&["/", "b", "enter"][..], &["K", "r", "enter"]] {
            for name in keys {
                let effects = key(&mut m, name, Origin::User);
                assert!(!effects.iter().any(|e| matches!(e, Effect::SaveLanguageRepo { .. })), "{keys:?}");
            }
        }
        assert_eq!(repos(&m), [""; 0]);
    }

    #[test]
    fn one_turned_off_while_asked_leaves_no_hover_waiting() {
        let mut m = with(&[APP]);
        open(&mut m, "/code/app/a.ts");
        placed(&mut m, "/code/app/a.ts", APP, APP);
        key(&mut m, "cmd-y", Origin::User);
        let set = r#"{"editor": {"language_servers": {"typescript": "/ts7/tsc"}}}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        assert_eq!((shows(&m), repos(&m).len()), (None, 0));
    }

    #[test]
    fn vims_k_asks_too_and_the_flag_off_ends_all() {
        let mut m = Model::default();
        let set = r#"{"editor": {"vim": true, "language_servers": {"typescript": "/ts7/tsc"}}, "language_repos": ["/code/app"]}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        open(&mut m, "/code/app/a.ts");
        placed(&mut m, "/code/app/a.ts", APP, APP);
        key(&mut m, "K", Origin::User);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Waiting), 1));
        let features = crate::features::Features::all().with(Feature::Language, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!((shows(&m), repos(&m).len()), (None, 0));
    }

    /// The user asks from the caret and the server says `to`, a line and a column.
    fn defined(m: &mut Model, ask: u64, file: &str, [line, column]: [u32; 2]) {
        key(m, "f12", Origin::User);
        assert_eq!(shows(m), Some(&Shows::Waiting));
        let spot = Spot { file: file.into(), line, column, utf16: true };
        step(m, Step::Found { ask, said: Ok(Some(spot)) }, Origin::System);
        assert_eq!(shows(m), None);
    }

    fn head(m: &Model) -> (PaneId, usize) {
        let pane = m.keyboard_viewer().unwrap();
        (pane, m.viewer(pane).unwrap().caret.as_ref().unwrap().head)
    }

    #[test]
    fn a_definition_is_gone_to_and_back_from() {
        let mut m = with(&[APP]);
        let (a, b) = ("/code/app/a.ts", "/code/app/b.ts");
        let (from, _) = open(&mut m, a);
        placed(&mut m, a, APP, APP);
        key(&mut m, "right", Origin::User);
        // In its own file: the caret alone.
        defined(&mut m, 1, a, [1, 4]);
        assert_eq!(head(&m), (from, 10));
        // Another: a tab beside, the caret there once it is read.
        defined(&mut m, 2, b, [1, 2]);
        let to = m.keyboard_viewer().unwrap();
        assert_ne!(to, from);
        assert!(m.stacked_behind(from), "a tab in its place");
        m.update(
            Action::ViewerRead { pane: to, path: b.into(), read: Read::Shown { lines: 2 } }.sent_by(Origin::System),
        );
        read_text(&mut m, to, b, "let a\n\u{1F600}let b\n", 1);
        assert_eq!(head(&m), (to, 10), "two UTF-16 units are the smile's four bytes");
        // Nobody else goes back.
        step(&mut m, Step::Back, Origin::Socket);
        assert_eq!(head(&m).0, to);
        step(&mut m, Step::Back, Origin::User);
        assert_eq!(head(&m), (from, 10));
        step(&mut m, Step::Back, Origin::User);
        assert_eq!(head(&m), (from, 1));
        assert!(!m.language_back());
        // Open already, it is gone to.
        defined(&mut m, 3, b, [0, 0]);
        assert_eq!(head(&m), (to, 0));
    }

    fn referred(m: &mut Model, ask: u64, found: &[(&str, u32, &str)]) -> Vec<Effect> {
        let one = |&(file, line, text): &(&str, u32, &str)| {
            let column = text.find("tide").unwrap() as u32;
            let at = Spot { file: file.into(), line, column, utf16: false };
            Reference { at, ends: column + 4, line: text.into() }
        };
        step(m, Step::Referred { ask, said: Ok(found.iter().map(one).collect()) }, Origin::System)
    }

    fn listed(m: &Model) -> Vec<(String, String)> {
        let palette = m.palette.as_ref().unwrap();
        let (rows, _) = palette.references.as_ref().unwrap().matches(palette.query.text());
        let name = |row: &Row| row.lit.iter().map(|at| row.text.chars().nth(*at).unwrap()).collect::<String>();
        rows.iter().map(|row| (row.place.clone(), name(row))).collect()
    }

    #[test]
    fn a_words_uses_are_listed_and_one_gone_to_and_back_from() {
        for keys in [&["shift-f12"][..], &["g", "r"]] {
            let mut m = if keys.len() > 1 { vim(APP) } else { with(&[APP]) };
            let (pane, _) = open(&mut m, A);
            read_text(&mut m, pane, A, "tide;\nlet b\ntide;\n", 2);
            placed(&mut m, A, APP, APP);
            step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
            keys.iter().for_each(|name| drop(key(&mut m, name, Origin::Socket)));
            assert!(m.language_hover().is_none(), "a client's");
            keys.iter().for_each(|name| drop(key(&mut m, name, Origin::User)));
            let ask = m.language_hover().unwrap().ask;
            referred(&mut m, ask + 1, &[(A, 0, "tide;")]);
            assert!(m.palette.is_none(), "another question's");
            let far = "/code/app/src/b.ts";
            let long = format!("    {}tide{} end", "é".repeat(200), "-".repeat(300));
            let found =
                [(far, 7, &*long), (A, 2, "tide;"), (A, 0, "\ttide;"), (A, 0, "\ttide;"), ("/lib/c.ts", 0, "tide")];
            referred(&mut m, ask, &found);
            let at = |place: &str| (place.to_string(), "tide".to_string());
            let own = A.strip_prefix("/code/app/").unwrap();
            let all = [at(&format!("{own}:1")), at(&format!("{own}:3")), at("src/b.ts:8"), at("/lib/c.ts:1")];
            assert_eq!(listed(&m), all, "the file's own first, each once");
            let palette = m.palette.as_ref().unwrap();
            assert_eq!((palette.references.as_ref().unwrap().word.as_str(), palette.count()), ("tide", 4));
            assert!(m.language_hover().is_none());
            // By its file and its code, in any order; none: it stays open.
            let ask = |m: &mut Model, text: &str| {
                m.palette.as_mut().unwrap().query = crate::edit::Field::new(text, 100);
                listed(m)
            };
            assert_eq!(ask(&mut m, "tide B.TS"), [at("src/b.ts:8")]);
            assert_eq!(ask(&mut m, "END"), [at("src/b.ts:8")], "past what is drawn");
            assert_eq!(ask(&mut m, "nowhere"), []);
            m.update(Action::PaletteChoose { index: None }.sent_by(Origin::User));
            assert!(m.palette.is_some());
            ask(&mut m, "b.ts");
            m.update(Action::PaletteChoose { index: None }.sent_by(Origin::User));
            assert!(m.palette.is_none() && m.on_file(m.focused.unwrap(), far));
            step(&mut m, Step::Back, Origin::User);
            assert_eq!(m.keyboard_viewer(), Some(pane));
        }
    }

    const FAR: &str = "/code/app/src/b.ts";

    /// `A` read, its server ready, and `F2` pressed on its first word: the question of it.
    fn names(m: &mut Model) -> (PaneId, u64) {
        let (pane, _) = open(m, A);
        read_text(m, pane, A, "tide;\nlet b\ntide;\n", 2);
        placed(m, A, APP, APP);
        step(m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        assert!(key(m, "f2", Origin::Socket).is_empty() && m.language_hover().is_none(), "a client's");
        let effects = key(m, "f2", Origin::User);
        let asks = |effect: &Effect| matches!(effect, Effect::LanguageAsk { want: Want::Rename, byte: 0, .. });
        assert!(effects.iter().any(asks), "{effects:?}");
        (pane, m.language.asks)
    }

    /// `to` typed over the name, and ↵: its question, if it is asked.
    fn rename_to(m: &mut Model, pane: PaneId, to: &str) -> Option<u64> {
        m.inline_input = Some(InlineInput::Rename { pane, text: crate::edit::Field::new(to, 200) });
        let effects = m.update(Action::InlineSubmit.sent_by(Origin::User));
        effects.iter().find_map(|effect| match effect {
            Effect::LanguageRename { ask, file, byte: 0, to: name, .. } if file == A && name == to => Some(*ask),
            _ => None,
        })
    }

    #[test]
    fn a_name_typed_over_the_code_stays_in_zen() {
        let mut m = with(&[APP]);
        let (_, ask) = names(&mut m);
        m.update(Action::Zen.sent_by(Origin::User));
        assert!(m.in_zen());
        step(&mut m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("swell".into()) }.sent_by(Origin::User));
        assert!(matches!(m.inline_input, Some(InlineInput::Rename { .. })) && m.in_zen());
    }

    fn named(m: &mut Model, to: &str) -> (PaneId, u64) {
        let (pane, ask) = names(m);
        step(m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        let ask = rename_to(m, pane, to).unwrap();
        (pane, ask)
    }

    /// `file`'s changes of `lines`' first four letters.
    fn changes(file: &str, lines: &[u32], text: Option<&str>) -> Changed {
        let at = |line, column| Spot { file: file.into(), line, column, utf16: true };
        let edits = lines.iter().map(|line| Edit { from: at(*line, 0), to: at(*line, 4), text: "swell".into() });
        Changed { file: file.into(), edits: edits.collect(), text: text.map(|text| (text.into(), Some([7, 7, 7]))) }
    }

    fn renamed(m: &mut Model, ask: u64, changed: Vec<Changed>) -> Vec<Effect> {
        step(m, Step::Renamed { ask, said: Ok(changed) }, Origin::System)
    }

    fn saved(effects: &[Effect]) -> Vec<(&str, &str)> {
        let of = |effect| match effect {
            &Effect::SaveFile { ref file, ref text, .. } => vec![(file.as_str(), &**text)],
            Effect::SaveClosed { writes } => writes.iter().map(|write| (write.file.as_str(), &*write.text)).collect(),
            _ => Vec::new(),
        };
        effects.iter().flat_map(of).collect()
    }

    fn said(m: &Model) -> &str {
        let Some(Shows::Said(text)) = shows(m) else { panic!("{:?}", shows(m)) };
        text.as_ref().unwrap_or_else(|why| why)
    }

    #[test]
    fn a_name_is_typed_over_and_one_that_is_none_is_not_asked() {
        let mut m = with(&[APP]);
        let (pane, ask) = names(&mut m);
        step(&mut m, Step::Renames { ask: ask + 1, said: Ok("tide".into()) }, Origin::System);
        assert!(m.inline_input.is_none(), "another question's");
        step(&mut m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        let Some(InlineInput::Rename { text, .. }) = &m.inline_input else { panic!() };
        assert_eq!(text.text(), "tide");
        for wrong in ["1 bad", "class", "a-b", "#x", "a²"] {
            assert_eq!(rename_to(&mut m, pane, wrong), None);
            assert!(matches!(shows(&m), Some(Shows::Naming { wrong: Some(_), .. })), "{wrong}");
            assert!(m.inline_input.is_some(), "{wrong}");
        }
        assert_eq!(rename_to(&mut m, pane, "tide"), None);
        assert!(m.inline_input.is_none() && m.language_hover().is_none(), "as it was");
        // Esc.
        let (_, ask) = names(&mut m);
        step(&mut m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        m.update(Action::InlineCancel.sent_by(Origin::User));
        assert!(m.inline_input.is_none() && m.language_hover().is_none());
        // The flag off.
        let (_, ask) = names(&mut m);
        step(&mut m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        m.update(Action::SetFeatures { features: crate::features::Features::default() }.sent_by(Origin::System));
        assert!(m.inline_input.is_none());
        let mut m = with(&[APP]);
        for refused in [Ok("'my key'".to_string()), Err("You cannot rename this element.".to_string())] {
            let (_, ask) = names(&mut m);
            step(&mut m, Step::Renames { ask, said: refused }, Origin::System);
            assert!(m.inline_input.is_none() && matches!(shows(&m), Some(Shows::Past(_) | Shows::Failed(_))));
        }
    }

    #[test]
    fn a_name_changes_in_each_file_open_or_not() {
        let mut m = with(&[APP]);
        let (pane, ask) = named(&mut m, "swell");
        let changed = vec![changes(A, &[2, 0], None), changes(FAR, &[0], Some("tide()\n"))];
        let effects = renamed(&mut m, ask, changed.clone());
        let save = m.saves;
        let both = [(A, "swell;\nlet b\nswell;\n"), (FAR, "swell()\n")];
        assert_eq!(saved(&effects), both, "the open one saved, as it was");
        let closed = |e: &Effect| matches!(e, Effect::SaveClosed { writes } if writes[0].expect == Some([7, 7, 7]));
        assert!(effects.iter().any(closed));
        assert_eq!(said(&m), "Renamed to swell in 3 places of 2 files.");
        assert!(saved(&renamed(&mut m, ask, changed)).is_empty(), "once");
        // It stays as they are saved.
        let own = effects.iter().find_map(|effect| match effect {
            Effect::SaveFile { save, .. } => Some(*save),
            _ => None,
        });
        for (file, save) in [(A, own.unwrap()), (FAR, save)] {
            let written = crate::caret::Saved::Written { stamp: Some([9, 9, 9]) };
            m.update(Action::ViewerSaved { file: file.into(), save, saved: written }.sent_by(Origin::System));
        }
        assert_eq!(said(&m), "Renamed to swell in 3 places of 2 files.");
        // One undo takes back all of a file's.
        assert!(m.keyboard_viewer() == Some(pane));
        key(&mut m, "cmd-z", Origin::User);
        assert_eq!(m.language_text(A), Some("tide;\nlet b\ntide;\n"));
        // The other opened before it is written: that save is not of its pane's text.
        let mut m = with(&[APP]);
        let (_, ask) = named(&mut m, "swell");
        renamed(&mut m, ask, vec![changes(A, &[0], None), changes(FAR, &[0], Some("tide()\n"))]);
        let (far, own) = (m.saves, m.buffers[A].saving.unwrap().0);
        open(&mut m, FAR);
        assert!(m.saves_as(A, own) && !m.saves_as(FAR, far));
    }

    #[test]
    fn an_unsaved_file_stays_so() {
        let mut m = with(&[APP]);
        let (pane, ask) = named(&mut m, "swell");
        let effects = renamed(&mut m, ask, vec![changes(A, &[0, 2], None)]);
        assert_eq!((saved(&effects).len(), said(&m)), (1, "Renamed to swell in 2 places of 1 file."));
        let mut m = with(&[APP]);
        names(&mut m);
        m.text_added(A, vec![(5..5, " //".into())], pane, None, &mut Vec::new());
        key(&mut m, "f2", Origin::User);
        let ask = m.language.asks;
        step(&mut m, Step::Renames { ask, said: Ok("tide".into()) }, Origin::System);
        let ask = rename_to(&mut m, pane, "swell").unwrap();
        let effects = renamed(&mut m, ask, vec![changes(A, &[0, 2], None)]);
        assert!(saved(&effects).is_empty());
        assert_eq!(m.language_text(A), Some("swell; //\nlet b\nswell;\n"));
        assert!(effects.iter().all(|effect| !matches!(effect, Effect::Failed { .. })));
    }

    /// Typed in, opened or closed since it was asked: its `tide` may be another's now.
    #[test]
    fn a_file_that_changed_since_it_was_asked_changes_nothing() {
        let both = || vec![changes(A, &[0, 2], None), changes(FAR, &[0], None)];
        let beside = |m: &mut Model| {
            let (pane, _) = open(m, FAR);
            read_text(m, pane, FAR, "tide;\n", 2);
            pane
        };
        let asked = || {
            let mut m = with(&[APP]);
            let pane = beside(&mut m);
            let (_, ask) = named(&mut m, "swell");
            (m, pane, ask)
        };
        let refused = |mut m: Model, ask, changed| {
            let effects = renamed(&mut m, ask, changed);
            assert!(saved(&effects).is_empty());
            assert_eq!(m.language_text(A), Some("tide;\nlet b\ntide;\n"));
            let why = "b.ts changed meanwhile: try again.";
            let failed = |effect: &Effect| matches!(effect, Effect::Failed { text } if text.ends_with(why));
            let card = matches!(shows(&m), Some(Shows::Said(Err(text))) if text.ends_with(why));
            assert!(card || effects.iter().any(failed), "{effects:?}");
        };
        let (mut m, _, ask) = asked();
        assert_eq!(saved(&renamed(&mut m, ask, both())).len(), 2, "as it was");
        let (mut m, pane, ask) = asked();
        m.text_added(FAR, vec![(5..5, " //".into())], pane, None, &mut Vec::new());
        refused(m, ask, both());
        let (mut m, pane, ask) = asked();
        m.update(Action::Close { pane: Some(pane) });
        assert_eq!(m.language_text(FAR), None);
        refused(m, ask, vec![changes(A, &[0, 2], None), changes(FAR, &[0], Some("tide;\n"))]);
        let mut m = with(&[APP]);
        let (_, ask) = named(&mut m, "swell");
        beside(&mut m);
        refused(m, ask, both());
        // One a program waits for is written where it is: not by a rename.
        let mut m = with(&[APP]);
        m.update(Action::Open { kind: crate::model::Kind::Terminal, axis: Axis::Right, beside: None });
        let (terminal, program) = (m.focused.unwrap(), Some("git".into()));
        let wait = crate::model::program_edit::Step::Ask { ticket: 7, terminal, path: FAR.into(), program };
        m.update(Action::ProgramEdit { wait }.sent_by(Origin::Socket));
        let pane = m.program_edits[0].pane;
        let read = Read::Shown { lines: 1 };
        m.update(Action::ViewerRead { pane, path: FAR.into(), read }.sent_by(Origin::System));
        read_text(&mut m, pane, FAR, "tide;\n", 2);
        let (_, ask) = named(&mut m, "swell");
        assert!(saved(&renamed(&mut m, ask, both())).is_empty());
        let waits = "Nothing was renamed. A program waits for b.ts: finish there first.";
        assert_eq!(said(&m), waits);
        // Its pane not read yet.
        m.viewers.get_mut(&pane).unwrap().file = None;
        let (_, ask) = named(&mut m, "swell");
        let closed = vec![changes(A, &[0, 2], None), changes(FAR, &[0], Some("tide;\n"))];
        assert!(saved(&renamed(&mut m, ask, closed)).is_empty());
        assert_eq!(said(&m), waits);
    }

    #[test]
    fn one_wrong_place_changes_nothing() {
        let own = || changes(A, &[0, 2], None);
        let (outside, module) = ("/code/other/b.ts", "/code/app/node_modules/b.ts");
        let wrong = [
            vec![],
            vec![own(), changes(A, &[1], None)],
            vec![own(), changes(FAR, &[0], Some("other\n"))],
            vec![own(), changes(FAR, &[0], Some("tidePool\n"))],
            vec![own(), changes(FAR, &[0], None)],
            vec![own(), changes(outside, &[0], Some("tide\n"))],
            vec![own(), changes(module, &[0], Some("tide\n"))],
        ];
        for changed in wrong {
            let mut m = with(&[APP]);
            let (_, ask) = named(&mut m, "swell");
            let effects = renamed(&mut m, ask, changed.clone());
            assert!(saved(&effects).is_empty(), "{changed:?}");
            assert_eq!(m.language_text(A), Some("tide;\nlet b\ntide;\n"));
            assert!(said(&m).starts_with("Nothing was renamed. "), "{changed:?}");
        }
    }

    #[test]
    fn a_write_that_failed_and_a_server_that_ended_are_said() {
        let mut m = with(&[APP]);
        let (_, ask) = named(&mut m, "swell");
        renamed(&mut m, ask, vec![changes(A, &[0], None), changes(FAR, &[0], Some("tide()\n"))]);
        let save = *m.language.writes.first().unwrap();
        let saved_as = |m: &mut Model, save, saved| {
            m.update(Action::ViewerSaved { file: FAR.into(), save, saved }.sent_by(Origin::System))
        };
        let effects = saved_as(&mut m, save, crate::caret::Saved::Changed { stamp: Some([8, 8, 8]) });
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Failed { text } if text.contains("b.ts"))));
        assert!(m.language_hover().is_none(), "nor does the card say all were");
        // One open: its own save, said once.
        let mut m = with(&[APP]);
        let (_, ask) = named(&mut m, "swell");
        let effects = renamed(&mut m, ask, vec![changes(A, &[0, 2], None)]);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::SaveFile { renames: true, .. })));
        let (save, full) = (m.saves, crate::caret::Saved::Failed { why: "disk full".into() });
        let effects = m.update(Action::ViewerSaved { file: A.into(), save, saved: full }.sent_by(Origin::System));
        let why = |effect: &Effect| matches!(effect, Effect::Failed { text } if text == "Renamed, but a.ts is not saved: disk full");
        assert!(effects.iter().any(why) && !effects.iter().any(|effect| matches!(effect, Effect::Notice { .. })));
        assert!(m.language_hover().is_none() && m.buffers[A].saving.is_none());
        // One file named twice, and two renames on their way.
        let mut m = with(&[APP]);
        let (_, first) = named(&mut m, "swell");
        let mut other = Vec::new();
        m.rename_ended("/code/other", &mut other);
        assert!(other.is_empty());
        let (_, second) = named(&mut m, "swell");
        let effects = renamed(&mut m, first, vec![changes(A, &[0], None), changes(A, &[2, 0], None)]);
        assert_eq!(saved(&effects), [(A, "swell;\nlet b\nswell;\n")]);
        let effects = renamed(&mut m, second, vec![changes(A, &[0], None)]);
        let why = |effect: &Effect| matches!(effect, Effect::Failed { text } if text.contains("changed meanwhile"));
        assert!(saved(&effects).is_empty() && effects.iter().any(why), "{effects:?}");
        // The caret moved on: still said.
        let mut m = with(&[APP]);
        let (_, _) = named(&mut m, "swell");
        m.language.hover = None;
        let ended = Step::Ended { repo: APP.into(), why: "gone".into() };
        let effects = step(&mut m, ended, Origin::System);
        let says =
            |effect: &Effect| matches!(effect, Effect::Failed { text } if text.starts_with("tide was not renamed."));
        assert!(effects.iter().any(says), "{effects:?}");
    }

    #[test]
    fn a_diffs_name_is_changed_in_its_file() {
        let mut m = with(&[APP]);
        diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        key(&mut m, "f2", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Past(DIFF)));
    }

    fn call_asked(effects: &[Effect]) -> Option<(u64, usize)> {
        ask_in(effects, Want::Call)
    }

    fn called(m: &mut Model, ask: u64, part: Option<&str>) -> Vec<Effect> {
        let call = part.map(|part| Call { part: part.into(), ..Call::default() });
        step(m, Step::Called { ask, said: Ok(call) }, Origin::System)
    }

    fn part(m: &Model) -> Option<&str> {
        m.language_call(m.focused.unwrap()).map(|(call, _)| call.part.as_str())
    }

    fn says(m: &mut Model, text: &str) -> Option<(u64, usize)> {
        let input = crate::caret::Input::Type { text: text.into(), over: None, mark: false };
        call_asked(&m.update(Action::ViewerInput { input, at: 0 }.sent_by(Origin::User)))
    }

    /// `A`, a file of `sail`, its server ready and the caret at its end.
    fn sailing() -> Model {
        let mut m = with(&[APP]);
        let (pane, _) = open(&mut m, A);
        read_text(&mut m, pane, A, "sail", 2);
        placed(&mut m, A, APP, APP);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        key(&mut m, "cmd-down", Origin::User);
        m
    }

    #[test]
    fn a_calls_parameters_come_as_it_is_typed_and_go_once_it_is_done() {
        let mut m = sailing();
        let (ask, at) = says(&mut m, "(").unwrap();
        assert_eq!((at, part(&m)), (5, None));
        // Typed on before the answer: one question at a time, then of where the caret is now.
        assert_eq!(says(&mut m, "a"), None);
        let (next, at) = call_asked(&called(&mut m, ask, Some("from"))).unwrap();
        assert_eq!((at, part(&m)), (6, Some("from")));
        assert!(called(&mut m, ask, None).is_empty() && part(&m).is_some(), "an old one's");
        assert_eq!(call_asked(&called(&mut m, next, Some("from"))), None);
        let (ask, _) = says(&mut m, ",").unwrap();
        called(&mut m, ask, Some("to"));
        assert_eq!((part(&m), m.language_call(m.focused.unwrap()).unwrap().1), (Some("to"), 5), "where it came");
        let (ask, _) = says(&mut m, ")").unwrap();
        called(&mut m, ask, None);
        assert!(part(&m).is_none());
        assert_eq!(says(&mut m, ";"), None, "in no call");
        // Esc.
        let (ask, _) = says(&mut m, "(").unwrap();
        called(&mut m, ask, Some("from"));
        key(&mut m, "escape", Origin::User);
        assert!(part(&m).is_none() && says(&mut m, "b").is_none());
        // Before it came, too.
        let (ask, _) = says(&mut m, "(").unwrap();
        key(&mut m, "escape", Origin::User);
        assert!(called(&mut m, ask, Some("from")).is_empty() && part(&m).is_none());
        // The key while it is on its way: one question, and it follows the caret after.
        says(&mut m, "(").unwrap();
        let (ask, _) = call_asked(&key(&mut m, "cmd-shift-space", Origin::User)).unwrap();
        called(&mut m, ask, Some("from"));
        assert_eq!(call_asked(&key(&mut m, "cmd-shift-space", Origin::User)), None, "on show");
        assert!(says(&mut m, ",").is_some());
        key(&mut m, "escape", Origin::User);
        // A client's typing, and the setting off: none.
        let input = crate::caret::Input::Type { text: "(".into(), over: None, mark: false };
        let typed = Action::ViewerInput { input, at: 0 };
        assert_eq!(call_asked(&m.update(typed.sent_by(Origin::Socket))), None);
        m.language.suggests = false;
        assert_eq!(says(&mut m, "("), None);
    }

    #[test]
    fn a_calls_parameters_are_asked_for_by_a_key_and_end_with_their_server() {
        let mut m = sailing();
        let ask = call_asked(&key(&mut m, "cmd-shift-space", Origin::User)).unwrap().0;
        called(&mut m, ask, None);
        assert_eq!(shows(&m), Some(&Shows::Nothing), "in no call");
        let ask = call_asked(&key(&mut m, "cmd-shift-space", Origin::User)).unwrap().0;
        assert_eq!(call_asked(&called(&mut m, ask, Some("from"))), None);
        assert!(m.language_hover().is_none() && part(&m) == Some("from"));
        step(&mut m, Step::Ended { repo: APP.into(), why: "gone".into() }, Origin::System);
        assert!(part(&m).is_none());
        // In vim's Normal nothing is typed.
        let mut m = vim(APP);
        open(&mut m, A);
        placed(&mut m, A, APP, APP);
        assert_eq!(call_asked(&key(&mut m, "cmd-shift-space", Origin::User)), None);
    }

    #[test]
    fn a_word_with_no_use_says_so_and_one_answered_too_late_opens_nothing() {
        let mut m = with(&[APP]);
        let (pane, _) = open(&mut m, A);
        read_text(&mut m, pane, A, "tide;\nlet b\n", 2);
        placed(&mut m, A, APP, APP);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        key(&mut m, "shift-f12", Origin::User);
        let ask = m.language_hover().unwrap().ask;
        referred(&mut m, ask, &[]);
        assert_eq!((shows(&m), m.palette.is_some()), (Some(&Shows::Nothing), false));
        key(&mut m, "shift-f12", Origin::User);
        let ask = m.language_hover().unwrap().ask;
        key(&mut m, "down", Origin::User);
        referred(&mut m, ask, &[(A, 0, "tide;")]);
        assert!(m.palette.is_none());
        // Another question's answer.
        key(&mut m, "cmd-y", Origin::User);
        let ask = m.language_hover().unwrap().ask;
        referred(&mut m, ask, &[(A, 0, "tide;")]);
        assert_eq!((shows(&m), m.palette.is_some()), (Some(&Shows::Waiting), false));
    }

    #[test]
    fn uses_past_the_most_say_so_and_outlive_the_pane_asked_in() {
        let mut m = with(&[APP]);
        let (pane, _) = open(&mut m, A);
        read_text(&mut m, pane, A, "tide;\nlet b\n", 2);
        placed(&mut m, A, APP, APP);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        key(&mut m, "shift-f12", Origin::User);
        let ask = m.language_hover().unwrap().ask;
        let far = "/code/app/src/b.ts";
        let many: Vec<_> = (0..=super::super::references::MOST as u32).map(|line| (far, line, "tide")).collect();
        referred(&mut m, ask, &many);
        let list = m.palette.as_ref().unwrap().references.as_ref().unwrap();
        assert_eq!((list.rows.len(), list.more, list.word.as_str()), (many.len() - 1, true, "tide"));
        m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::System));
        assert!(m.language_text(A).is_none());
        m.update(Action::PaletteChoose { index: None }.sent_by(Origin::User));
        assert!(m.palette.is_none() && m.on_file(m.focused.unwrap(), far));
    }

    #[test]
    fn a_definition_too_late_moves_nothing() {
        let mut m = with(&[APP]);
        let a = "/code/app/a.ts";
        let (from, _) = open(&mut m, a);
        placed(&mut m, a, APP, APP);
        key(&mut m, "f12", Origin::User);
        key(&mut m, "right", Origin::User);
        let spot = Spot { file: "/code/app/b.ts".into(), line: 0, column: 0, utf16: true };
        step(&mut m, Step::Found { ask: 1, said: Ok(Some(spot)) }, Origin::System);
        assert_eq!((head(&m), m.viewers.len()), ((from, 1), 1));
        key(&mut m, "f12", Origin::Socket);
        assert_eq!(shows(&m), None, "a client's");
        // Nor under the sneak labels, begun meanwhile.
        key(&mut m, "f12", Origin::User);
        let (source, frame) = (crate::ax::Source::Own { id: "a".into() }, crate::ax::Frame::new(0., 0., 9., 9.));
        let label = crate::ax::Target { source, frame, clip: None, key: None, beside: false };
        m.update(Action::SneakEnter { targets: vec![label] }.sent_by(Origin::User));
        assert_eq!((m.mode(), shows(&m)), (Mode::Sneak, Some(&Shows::Waiting)));
        let (ask, spot) = (m.language.asks, Spot { file: "/code/app/b.ts".into(), line: 0, column: 0, utf16: true });
        step(&mut m, Step::Found { ask, said: Ok(Some(spot)) }, Origin::System);
        assert_eq!((m.focused, m.viewers.len()), (Some(from), 1));
    }

    #[test]
    fn vims_gd_goes_and_ctrl_o_comes_back_across_files() {
        let mut m = vim(APP);
        let (a, b) = ("/code/app/a.ts", "/code/app/b.ts");
        let to = open(&mut m, b).0;
        let from = open(&mut m, a).0;
        placed(&mut m, a, APP, APP);
        for (ask, file, at) in [(1, a, [1, 4]), (2, b, [1, 0])] {
            for name in ["g", "d"] {
                key(&mut m, name, Origin::User);
            }
            let spot = Spot { file: file.into(), line: at[0], column: at[1], utf16: true };
            step(&mut m, Step::Found { ask, said: Ok(Some(spot)) }, Origin::System);
        }
        assert_eq!(head(&m), (to, 6));
        // A jump of its own first, then the other file, then that one's.
        key(&mut m, "g", Origin::User);
        key(&mut m, "g", Origin::User);
        for at in [(to, 6), (from, 10), (from, 0)] {
            key(&mut m, "ctrl-o", Origin::User);
            assert_eq!(head(&m), at);
        }
    }

    fn vim(repos: &str) -> Model {
        let mut m = Model::default();
        let set = format!(
            r#"{{"editor": {{"vim": true, "language_servers": {{"typescript": "/ts7/tsc"}}}}, "language_repos": ["{repos}"]}}"#
        );
        m.update(Action::SettingsRead { text: set, written: false }.sent_by(Origin::System));
        m
    }

    fn keys(m: &mut Model, keys: &str) {
        keys.split(' ').for_each(|name| drop(key(m, name, Origin::User)));
    }

    #[test]
    fn ctrl_o_takes_vims_jumps_first_and_survives_a_tab_closed() {
        let mut m = vim(APP);
        let [a, b, c] = ["a", "b", "c"].map(|name| format!("/code/app/{name}.ts"));
        let [third, to, from] = [&c, &b, &a].map(|file| open(&mut m, file).0);
        for file in [&a, &b, &c] {
            placed(&mut m, file, APP, APP);
        }
        defined(&mut m, 1, &b, [1, 4]);
        // To the same line, within `b`: vim's jump, undone first.
        defined(&mut m, 2, &b, [1, 0]);
        // In Visual nothing.
        keys(&mut m, "v ctrl-o escape");
        assert_eq!(head(&m), (to, 6));
        keys(&mut m, "ctrl-o");
        assert_eq!(head(&m), (to, 10));
        // On to a third, which is closed.
        defined(&mut m, 3, &c, [0, 0]);
        m.update(Action::Close { pane: Some(third) });
        m.update(Action::Focus { pane: to });
        keys(&mut m, "ctrl-o");
        assert_eq!(head(&m), (from, 0));
        assert!(!m.language_back());
    }

    #[test]
    fn a_definition_where_the_caret_is_leaves_no_way_back() {
        let mut m = with(&[APP]);
        let a = "/code/app/a.ts";
        open(&mut m, a);
        placed(&mut m, a, APP, APP);
        defined(&mut m, 1, a, [0, 0]);
        assert!(!m.language_back());
    }

    #[test]
    fn a_file_still_read_is_gone_to_and_left_again() {
        let mut m = with(&[APP]);
        let (a, b) = ("/code/app/a.ts", "/code/app/b.ts");
        let (from, _) = open(&mut m, a);
        placed(&mut m, a, APP, APP);
        defined(&mut m, 1, b, [1, 0]);
        let to = m.keyboard_viewer().unwrap();
        step(&mut m, Step::Back, Origin::User);
        assert_eq!(head(&m), (from, 0));
        // The same viewer, unread, not a second.
        defined(&mut m, 2, b, [1, 0]);
        assert_eq!((m.keyboard_viewer(), m.viewers.len()), (Some(to), 2));
        m.update(
            Action::ViewerRead { pane: to, path: b.into(), read: Read::Shown { lines: 2 } }.sent_by(Origin::System),
        );
        read_text(&mut m, to, b, "let a\nlet b\n", 1);
        assert_eq!(head(&m), (to, 6));
    }

    #[test]
    fn zen_goes_with_the_definition() {
        let mut m = with(&[APP]);
        let a = "/code/app/a.ts";
        open(&mut m, a);
        placed(&mut m, a, APP, APP);
        m.update(Action::Zen);
        defined(&mut m, 1, "/code/app/b.ts", [0, 0]);
        let to = m.keyboard_viewer().unwrap();
        assert_eq!((m.viewers.len(), m.drawn_panes()), (2, vec![to]));
    }

    fn offer(label: &str, from: Option<Spot>) -> Offer {
        let (label, filter, text) = (label.to_string(), label.to_string(), label.to_string());
        Offer {
            label,
            kind: "field",
            detail: String::new(),
            filter,
            text,
            from,
            past: 0,
            adds: None,
            stops: Vec::new(),
            edits: Vec::new(),
        }
    }

    fn typed(m: &mut Model, text: &str) {
        let input = crate::caret::Input::Type { text: text.into(), over: None, mark: false };
        m.update(Action::ViewerInput { input, at: 0 }.sent_by(Origin::User));
    }

    fn text(m: &Model) -> &str {
        m.language_text(A).unwrap()
    }

    fn labels(m: &Model) -> Vec<&str> {
        m.completions().map_or(Vec::new(), |list| list.rows.iter().map(|row| row.offer.label.as_str()).collect())
    }

    const A: &str = "/code/app/a.ts";

    /// `offers` for the word at the caret, asked for as question `ask`.
    fn offered(m: &mut Model, ask: u64, offers: Vec<Offer>) {
        key(m, "ctrl-space", Origin::User);
        assert_eq!(shows(m), Some(&Shows::Waiting));
        step(m, Step::Offered { ask, said: Ok(offers) }, Origin::System);
    }

    fn typing(m: &mut Model) {
        open(m, A);
        placed(m, A, APP, APP);
    }

    #[test]
    fn a_list_narrows_as_its_word_is_typed_and_one_taken_is_one_undo() {
        let mut m = with(&[APP]);
        typing(&mut m);
        typed(&mut m, "o.t");
        // Typed on while it is asked.
        key(&mut m, "ctrl-space", Origin::User);
        typed(&mut m, "i");
        let offers = ["other", "timid", "tide", "Tile"].map(|label| offer(label, None)).to_vec();
        step(&mut m, Step::Offered { ask: 1, said: Ok(offers) }, Origin::System);
        assert_eq!(labels(&m), ["timid", "tide", "Tile"]);
        typed(&mut m, "d");
        assert_eq!(labels(&m), ["tide", "timid"], "its start, then its letters");
        key(&mut m, "backspace", Origin::User);
        assert_eq!(labels(&m), ["timid", "tide", "Tile"]);
        // Nobody else's key or word moves in it, or takes one.
        for name in ["down", "enter", "tab", "escape"] {
            key(&mut m, name, Origin::Socket);
        }
        step(&mut m, Step::Take { row: 0 }, Origin::Socket);
        assert_eq!((m.completions().unwrap().selected, text(&m)), (0, "o.tilet a\nlet b\n"));
        keys(&mut m, "up up enter");
        assert_eq!((text(&m), shows(&m)), ("o.tidelet a\nlet b\n", None));
        key(&mut m, "cmd-z", Origin::User);
        assert_eq!(text(&m), "o.tilet a\nlet b\n");
    }

    #[test]
    fn a_list_goes_with_its_word() {
        let mut m = with(&[APP]);
        typing(&mut m);
        typed(&mut m, "ti");
        let offers = || vec![offer("tide", None)];
        for (n, leaves) in ["left", "escape", "backspace backspace backspace", "cmd-down"].into_iter().enumerate() {
            offered(&mut m, n as u64 + 1, offers());
            assert_eq!(labels(&m), ["tide"], "{leaves}");
            keys(&mut m, leaves);
            assert_eq!(shows(&m), None, "{leaves}");
            keys(&mut m, "cmd-up");
            typed(&mut m, " ti");
        }
        for text in [".", "x", "\n"] {
            let ask = m.language.asks + 1;
            offered(&mut m, ask, offers());
            typed(&mut m, text);
            assert_eq!(shows(&m), None, "{text:?}");
            typed(&mut m, " ti");
        }
        // None that matches; and an answer too late.
        let ask = m.language.asks + 1;
        offered(&mut m, ask, vec![offer("no", None)]);
        assert_eq!(shows(&m), Some(&Shows::Nothing));
        key(&mut m, "escape", Origin::User);
        step(&mut m, Step::Offered { ask, said: Ok(offers()) }, Origin::System);
        assert_eq!(shows(&m), None);
    }

    #[test]
    fn an_offer_takes_the_text_it_says_on_its_own_line() {
        let spot = |line, column| Some(Spot { file: A.into(), line, column, utf16: true });
        let may = |from| Offer { filter: ".a".into(), text: "?.a".into(), ..offer("a", from) };
        let took = |offer: Offer| {
            let mut m = with(&[APP]);
            typing(&mut m);
            typed(&mut m, "é.a");
            offered(&mut m, 1, vec![offer]);
            key(&mut m, "tab", Origin::User);
            text(&m).to_string()
        };
        assert_eq!(took(may(spot(0, 1))), "é?.alet a\nlet b\n");
        // After the caret: the word's start.
        assert_eq!(took(offer("ab", spot(1, 0))), "é.ablet a\nlet b\n");
    }

    #[test]
    fn vim_asks_in_insert_alone_and_repeats_what_was_taken() {
        let mut m = vim(APP);
        typing(&mut m);
        key(&mut m, "ctrl-space", Origin::User);
        assert_eq!(shows(&m), None, "Normal");
        keys(&mut m, "i");
        typed(&mut m, "ti");
        offered(&mut m, 1, vec![offer("timid", None), offer("tide", None)]);
        keys(&mut m, "ctrl-n enter escape");
        assert_eq!(text(&m), "tidelet a\nlet b\n");
        keys(&mut m, "j 0 .");
        assert_eq!(text(&m), "tidelet a\ntidelet b\n");
        keys(&mut m, "u u");
        assert_eq!(text(&m), "let a\nlet b\n");
    }

    #[test]
    fn a_question_typed_past_turns_nothing_on() {
        let mut m = with(&[]);
        typing(&mut m);
        typed(&mut m, "t");
        key(&mut m, "ctrl-space", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Trust { repo: APP.into() }));
        typed(&mut m, "i");
        assert_eq!(shows(&m), None);
        let effects = key(&mut m, "enter", Origin::User);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::SaveLanguageRepo { .. })), "{effects:?}");
        assert_eq!((text(&m), m.language_on(APP)), ("ti\nlet a\nlet b\n", false));
    }

    #[test]
    fn a_list_goes_with_the_text_around_it_a_selection_and_its_repository() {
        let listed = |before: &str| {
            let mut m = with(&[APP]);
            typing(&mut m);
            typed(&mut m, before);
            offered(&mut m, 1, vec![offer("tide", None)]);
            assert_eq!(labels(&m), ["tide"]);
            m
        };
        // As long as it was, another's fields.
        let mut m = listed("a.t");
        let input = crate::caret::Input::Type { text: "b.t".into(), over: Some([0, 3]), mark: false };
        m.update(Action::ViewerInput { input, at: 0 }.sent_by(Origin::User));
        assert_eq!((shows(&m), text(&m)), (None, "b.tlet a\nlet b\n"));
        let mut m = listed("t");
        key(&mut m, "cmd-a", Origin::User);
        assert_eq!(shows(&m), None);
        let mut m = listed("t");
        let set = r#"{"editor": {"language_servers": {"typescript": "/ts7/tsc"}}}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        assert_eq!(shows(&m), None);
    }

    #[test]
    fn a_list_stays_as_its_view_follows_the_caret() {
        let mut m = with(&[APP]);
        typing(&mut m);
        let pane = m.keyboard_viewer().unwrap();
        let measured = |m: &mut Model, page| {
            let wraps = Action::ViewerWraps { pane, wraps: Vec::new(), size: Some([6, page]), edited: true };
            m.update(wraps.sent_by(Origin::System));
        };
        measured(&mut m, 20);
        typed(&mut m, "\n\n\n\nt");
        offered(&mut m, 1, vec![offer("tide", None)]);
        let was = m.viewer(pane).unwrap().top;
        measured(&mut m, 2);
        assert_ne!(m.viewer(pane).unwrap().top, was);
        assert_eq!(labels(&m), ["tide"]);
    }

    #[test]
    fn an_offer_takes_the_rest_of_its_string_too_and_vim_repeats_it() {
        let mut m = vim(APP);
        typing(&mut m);
        keys(&mut m, "i");
        typed(&mut m, "'pri😀y' 'pri😀y' ");
        keys(&mut m, "escape 0 l l i");
        let from = Some(Spot { file: A.into(), line: 0, column: 1, utf16: true });
        // `ri😀y`: 5 units.
        let rest = Offer { past: 5, filter: "pone".into(), ..offer("one", from) };
        offered(&mut m, 1, vec![rest]);
        keys(&mut m, "enter escape");
        assert_eq!(text(&m), "'one' 'pri😀y' let a\nlet b\n");
        keys(&mut m, "w w l l .");
        assert_eq!(text(&m), "'one' 'one' let a\nlet b\n");
    }

    #[test]
    fn a_letter_of_two_characters_is_of_its_word() {
        let mut m = with(&[APP]);
        typing(&mut m);
        typed(&mut m, "cafe\u{301}");
        offered(&mut m, 1, vec![offer("cafe\u{301}s", None)]);
        key(&mut m, "enter", Origin::User);
        assert_eq!(text(&m), "cafe\u{301}slet a\nlet b\n");
    }

    /// The model's next question of a word's uses: its number and byte.
    fn uses_asked(effects: &[Effect]) -> Option<(u64, usize)> {
        ask_in(effects, Want::Uses)
    }

    fn ask_in(effects: &[Effect], of: Want) -> Option<(u64, usize)> {
        effects.iter().find_map(|effect| match effect {
            Effect::LanguageAsk { ask, want, byte, .. } if *want == of => Some((*ask, *byte)),
            _ => None,
        })
    }

    fn tick(m: &mut Model, now: u64) -> Vec<Effect> {
        m.update(Action::Tick { now }.sent_by(Origin::System))
    }

    fn rest(m: &mut Model, now: u64) -> Vec<Effect> {
        step(m, Step::Rest { now }, Origin::System)
    }

    fn used(m: &mut Model, ask: u64, uses: &[(usize, [usize; 2])]) {
        let uses = uses.iter().map(|(line, columns)| Use { line: *line, columns: *columns }).collect();
        step(m, Step::Used { ask, uses, utf16: true }, Origin::System);
    }

    #[test]
    fn a_words_other_uses_are_lit_once_the_caret_rests_on_it() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        let (pane, _) = open(&mut m, file);
        read_text(&mut m, pane, file, "let é = tide;\nétide(tide)\n", 2);
        placed(&mut m, file, APP, APP);
        for _ in 0..8 {
            key(&mut m, "right", Origin::User);
        }
        assert_eq!((uses_asked(&tick(&mut m, 1000)), m.uses_due()), (None, None), "never of one not ready");
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        // The rest is from when it came, not the last tick.
        assert!(m.language_rests(1900));
        assert_eq!(uses_asked(&rest(&mut m, 1900)), None);
        assert_eq!((m.next_due(), m.language_rests(2049)), (Some(1900 + REST_MS), false));
        assert_eq!(uses_asked(&rest(&mut m, 2049)), None);
        // Along the word it still rests there; on another it starts over.
        key(&mut m, "right", Origin::User);
        assert_eq!(m.uses_due(), Some(1900 + REST_MS));
        let (ask, byte) = uses_asked(&rest(&mut m, 1900 + REST_MS)).unwrap();
        assert_eq!((byte, m.uses_due()), ("let é = ".len(), None));
        assert_eq!(uses_asked(&tick(&mut m, 5000)), None, "asked once");
        let lit = |m: &Model, row: usize| m.language_uses(pane, row, Some(row as u32)).to_vec();
        used(&mut m, ask + 1, &[(0, [8, 12]), (1, [6, 10])]);
        assert!(lit(&m, 0).is_empty(), "another question's");
        used(&mut m, ask, &[(0, [8, 12]), (1, [6, 10]), (9, [0, 4])]);
        assert_eq!((lit(&m, 0), lit(&m, 1)), (vec![9..13], vec![7..11]));
        // A question of the user's leaves them be, and is not theirs.
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!((shows(&m), lit(&m, 1)), (Some(&Shows::Waiting), vec![7..11]));
        key(&mut m, "escape", Origin::User);
        // Typed in, or left, they go.
        m.update(Action::ViewerKey { key: "backspace".into() });
        assert!(lit(&m, 0).is_empty());
        rest(&mut m, 6000);
        let (ask, _) = uses_asked(&tick(&mut m, 6000 + REST_MS)).unwrap();
        used(&mut m, ask, &[(0, [8, 11]), (0, [8, 11]), (0, [90, 91]), (7, [0, 3])]);
        assert!(lit(&m, 0).is_empty(), "the word alone");
        key(&mut m, "left", Origin::User);
        key(&mut m, "left", Origin::User);
        assert_eq!((uses_asked(&tick(&mut m, 7000)), m.uses_due()), (None, None), "on no word");
        // A selection is no rest.
        key(&mut m, "shift-right", Origin::User);
        key(&mut m, "shift-right", Origin::User);
        assert_eq!(m.uses_due(), None);
    }

    #[test]
    fn a_word_defined_elsewhere_says_so_once_the_caret_rests_on_it() {
        let mut m = with(&[APP]);
        let (pane, _) = open(&mut m, A);
        read_text(&mut m, pane, A, "let a\n  é = tide(1)\n", 2);
        placed(&mut m, A, APP, APP);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        key(&mut m, "down", Origin::User);
        (0..8).for_each(|_| drop(key(&mut m, "right", Origin::User)));
        rest(&mut m, 1000);
        let effects = rest(&mut m, 1000 + REST_MS);
        let (ask, byte) = ask_in(&effects, Want::Leads).unwrap();
        assert_eq!(byte, "let a\n  é = ".len());
        let leads = |m: &Model| m.language_leads(pane, 1);
        for (ask, places, want) in [(ask + 1, 2, None), (ask, 0, None), (ask, 2, Some((7..11, 2)))] {
            step(&mut m, Step::Leads { ask, places }, Origin::System);
            assert_eq!((leads(&m), m.language_leads(pane, 0)), (want, None));
        }
        // Along the word it stays; off it, it goes.
        key(&mut m, "left", Origin::User);
        assert!(leads(&m).is_some());
        (0..4).for_each(|_| drop(key(&mut m, "left", Origin::User)));
        assert_eq!(leads(&m), None);
    }

    /// Several: listed as its uses are, and gone to from there.
    #[test]
    fn a_word_defined_in_several_places_lists_them() {
        let mut m = with(&[APP]);
        let (pane, _) = open(&mut m, A);
        read_text(&mut m, pane, A, "tide;\nlet b\n", 2);
        placed(&mut m, A, APP, APP);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        key(&mut m, "f12", Origin::User);
        let ask = m.language_hover().unwrap().ask;
        referred(&mut m, ask, &[(FAR, 0, "type tide"), (FAR, 4, "const tide")]);
        let list = m.palette.as_ref().and_then(|palette| palette.references.as_ref()).unwrap();
        assert!(list.defined && list.rows.len() == 2);
    }

    fn problems_asked(effects: &[Effect]) -> Vec<(u64, &str)> {
        let asked = |effect| match effect {
            &Effect::LanguageAsk { ask, want: Want::Problems, ref file, .. } => Some((ask, file.as_str())),
            _ => None,
        };
        effects.iter().filter_map(asked).collect()
    }

    fn fault(from: [usize; 2], to: [usize; 2], level: Level) -> Fault {
        Fault { from, to, level, text: format!("{level:?} {from:?}") }
    }

    fn faulty(m: &mut Model, ask: u64, faults: Vec<Fault>) {
        step(m, Step::Faults { ask, faults: Ok(faults), utf16: true }, Origin::System);
    }

    /// `A` open with `text`, its server ready and asked what is wrong, at 1000: the pane and the question.
    fn asked_of(m: &mut Model, text: &str) -> (PaneId, u64) {
        let (pane, _) = open(m, A);
        read_text(m, pane, A, text, 2);
        placed(m, A, APP, APP);
        step(m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        rest(m, 1000);
        let asked = rest(m, 1400);
        (pane, problems_asked(&asked)[0].0)
    }

    fn wrong(m: &Model, pane: PaneId, row: usize) -> Vec<(Range<usize>, Level)> {
        m.language_problems(pane, row, Some(row as u32))
    }

    #[test]
    fn what_is_wrong_is_asked_once_a_text_rests_and_its_marks_move_with_it() {
        let mut m = with(&[APP]);
        let (pane, ask) = asked_of(&mut m, "let é = tide\n\nlet b\n");
        assert!(problems_asked(&rest(&mut m, 9000)).is_empty(), "asked once");
        faulty(&mut m, ask + 1, vec![fault([0, 0], [0, 3], Level::Error)]);
        assert!(wrong(&m, pane, 0).is_empty(), "another question's");
        // The second is past its line's end, the third on an empty line, then one over two lines and the one between; the last is past the file.
        let faults = vec![
            fault([0, 4], [0, 5], Level::Error),
            fault([0, 4], [0, 5], Level::Hint),
            fault([0, 12], [0, 12], Level::Warning),
            fault([1, 0], [1, 0], Level::Error),
            fault([0, 8], [2, 3], Level::Hint),
            fault([7, 0], [9, 0], Level::Error),
        ];
        faulty(&mut m, ask, faults);
        assert_eq!(wrong(&m, pane, 0), [(9..13, Level::Hint), (12..13, Level::Warning), (4..6, Level::Error)]);
        assert_eq!((wrong(&m, pane, 1), wrong(&m, pane, 2)), (vec![(0..0, Level::Error)], vec![(0..3, Level::Hint)]));
        assert_eq!(m.language_status(), Some(Status::Finds([2, 1])));
        assert_eq!(m.language_status().unwrap().text(), "TypeScript: 2 errors, 1 warning");
        // Typed before, they move; a failure to answer leaves them.
        typed(&mut m, "xy");
        assert_eq!(wrong(&m, pane, 0)[2], (6..8, Level::Error));
        assert!(problems_asked(&rest(&mut m, 10_000)).is_empty() && problems_asked(&rest(&mut m, 10_399)).is_empty());
        let ask = problems_asked(&rest(&mut m, 10_400))[0].0;
        step(&mut m, Step::Faults { ask, faults: Err("busy".into()), utf16: true }, Origin::System);
        assert_eq!(wrong(&m, pane, 0)[2], (6..8, Level::Error));
        // One whose text goes, goes.
        for name in ["cmd-a", "backspace"] {
            key(&mut m, name, Origin::User);
        }
        assert!(wrong(&m, pane, 0).iter().all(|(at, _)| at.is_empty()), "{:?}", wrong(&m, pane, 0));
        // What is typed at either end of one is no part of it.
        let mut m = with(&[APP]);
        let (pane, ask) = asked_of(&mut m, "bad\n");
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        typed(&mut m, "x ");
        assert_eq!(wrong(&m, pane, 0), [(2..5, Level::Error)]);
        key(&mut m, "cmd-right", Origin::User);
        typed(&mut m, ";");
        assert_eq!(wrong(&m, pane, 0), [(2..5, Level::Error)]);
        // Read again, they were of another text.
        let mut m = with(&[APP]);
        let (pane, ask) = asked_of(&mut m, "let b\n");
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        assert_eq!(wrong(&m, pane, 0).len(), 1);
        read_text(&mut m, pane, A, "let é = tide\n", 3);
        assert!(wrong(&m, pane, 0).is_empty());
    }

    #[test]
    fn what_is_wrong_is_asked_again_as_another_file_changes_and_goes_with_the_server() {
        let mut m = with(&[APP]);
        let (pane, ask) = asked_of(&mut m, "let a\n");
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        step(&mut m, Step::Again { repo: "/code/other".into() }, Origin::System);
        assert_eq!(m.rest_due(), None);
        step(&mut m, Step::Again { repo: APP.into() }, Origin::System);
        assert_eq!((m.rest_due(), wrong(&m, pane, 0).len()), (Some(0), 1));
        rest(&mut m, 2000);
        assert_eq!(problems_asked(&rest(&mut m, 2400)).len(), 1);
        // Another opened: both, once each. One not on show is not asked about.
        let (other, _) = open(&mut m, "/code/app/b.ts");
        placed(&mut m, "/code/app/b.ts", APP, APP);
        rest(&mut m, 3000);
        let asked = rest(&mut m, 3400);
        assert_eq!(problems_asked(&asked).iter().map(|(_, file)| *file).collect::<Vec<_>>(), [A, "/code/app/b.ts"]);
        m.update(Action::NewTab.sent_by(Origin::User));
        step(&mut m, Step::Again { repo: APP.into() }, Origin::System);
        rest(&mut m, 4000);
        assert_eq!((m.seen(other), problems_asked(&rest(&mut m, 4400)).len()), (false, 1));
        step(&mut m, Step::Ended { repo: APP.into(), why: "gone".into() }, Origin::System);
        assert!(wrong(&m, pane, 0).is_empty());
    }

    #[test]
    fn typing_in_one_repository_leaves_what_is_asked_of_another() {
        let mut m = with(&[APP, "/code/lib"]);
        let (pane, ask) = asked_of(&mut m, "let a\n");
        let (other, _) = open(&mut m, "/code/lib/b.ts");
        read_text(&mut m, other, "/code/lib/b.ts", "let b\n", 3);
        placed(&mut m, "/code/lib/b.ts", "/code/lib", "/code/lib");
        step(&mut m, Step::At { repo: "/code/lib".into(), at: Doing::Ready }, Origin::System);
        typed(&mut m, "x");
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        assert_eq!(wrong(&m, pane, 0).len(), 1);
    }

    #[test]
    fn f8_says_why_none_came_and_asks_again() {
        let mut m = with(&[APP]);
        let (_, ask) = asked_of(&mut m, "let a\n");
        step(&mut m, Step::Faults { ask, faults: Err("busy".into()), utf16: true }, Origin::System);
        assert_eq!(m.rest_due(), None, "not by itself");
        let why = Effect::Notice { text: "TypeScript's server: busy".into() };
        assert!(key(&mut m, "f8", Origin::User).contains(&why));
        rest(&mut m, 2000);
        assert_eq!(problems_asked(&rest(&mut m, 2400)).len(), 1);
    }

    #[test]
    fn one_on_an_empty_line_is_said_there_alone() {
        let mut m = with(&[APP]);
        let (_, ask) = asked_of(&mut m, "let a\n\nlet b\n");
        faulty(&mut m, ask, vec![fault([1, 0], [1, 0], Level::Error)]);
        let said = |m: &mut Model| {
            key(m, "cmd-y", Origin::User);
            m.hover_problems().len()
        };
        key(&mut m, "f8", Origin::User);
        assert_eq!(m.hover_problems().len(), 1);
        for name in ["escape", "down"] {
            key(&mut m, name, Origin::User);
        }
        assert_eq!((said(&mut m), m.language_hover().is_some()), (0, true));
    }

    #[test]
    fn f8_goes_round_the_errors_and_says_each() {
        let mut m = vim(APP);
        let (pane, ask) = asked_of(&mut m, "let a = b\nlet c\n");
        let notice = |effects: &[Effect], text: &str| effects.contains(&Effect::Notice { text: text.into() });
        assert!(notice(&key(&mut m, "f8", Origin::User), "TypeScript is still reading this file"));
        faulty(&mut m, ask, Vec::new());
        assert!(notice(&key(&mut m, "f8", Origin::User), "No errors or warnings here"));
        step(&mut m, Step::Again { repo: APP.into() }, Origin::System);
        rest(&mut m, 2000);
        let ask = problems_asked(&rest(&mut m, 2400))[0].0;
        // The last is past its line's end: Normal mode's caret is on its last character.
        let faults = vec![
            fault([0, 4], [0, 5], Level::Error),
            fault([0, 4], [0, 9], Level::Warning),
            fault([0, 8], [0, 9], Level::Hint),
            fault([1, 5], [1, 5], Level::Error),
        ];
        faulty(&mut m, ask, faults);
        let head = |m: &Model| m.viewer(pane).unwrap().caret.as_ref().unwrap().head;
        let said = |m: &Model| m.hover_problems().iter().map(|problem| problem.level).collect::<Vec<_>>();
        let goes = |m: &mut Model, names: &[&str]| {
            names.iter().for_each(|name| drop(key(m, name, Origin::User)));
            (head(m), said(m))
        };
        assert_eq!(goes(&mut m, &["f8"]), (4, vec![Level::Error, Level::Warning]));
        assert_eq!((shows(&m), m.language_hover().unwrap().want), (Some(&Shows::Waiting), Want::Hover));
        assert_eq!(goes(&mut m, &["]", "d"]), (14, vec![Level::Error]));
        assert_eq!(goes(&mut m, &["f8"]).0, 4, "round the end");
        assert_eq!(goes(&mut m, &["[", "d"]).0, 14);
        assert_eq!(goes(&mut m, &["2", "[", "d"]).0, 14);
        assert_eq!(goes(&mut m, &["shift-f8"]).0, 4);
        // Never a client's.
        key(&mut m, "f8", Origin::Socket);
        assert_eq!(head(&m), 4);
        // A hint is said where it is.
        assert_eq!(goes(&mut m, &["escape", "$", "K"]), (8, vec![Level::Warning, Level::Hint]));
    }

    #[test]
    fn a_diff_shows_what_is_wrong_on_the_lines_of_the_file_as_it_is_now() {
        let mut m = with(&[APP]);
        let pane = diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        after(&mut m, "let a\nlet b\n", None);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        rest(&mut m, 1000);
        let asked = rest(&mut m, 1400);
        let ask = problems_asked(&asked)[0].0;
        faulty(&mut m, ask, vec![fault([1, 0], [1, 3], Level::Error)]);
        let lit = |m: &Model, row: usize, line| m.language_problems(pane, row, line);
        assert_eq!(lit(&m, 2, Some(1)), [(0..3, Level::Error)]);
        assert!(lit(&m, 1, None).is_empty() && lit(&m, 1, Some(1)).is_empty(), "a line removed, or another now");
        assert_eq!(m.language_status(), Some(Status::Runs(Doing::Ready)));
        for keys in [&["f8"][..], &["]", "d"], &["[", "d"]] {
            let went: Vec<Effect> = keys.iter().flat_map(|name| key(&mut m, name, Origin::User)).collect();
            assert!(went.iter().any(|effect| matches!(effect, Effect::Notice { .. })), "{keys:?}: {went:?}");
        }
        m.language.asks += 1;
        after(&mut m, "let a\nlet c\n", None);
        assert!(lit(&m, 2, Some(1)).is_empty());
        assert_eq!(m.rest_due(), Some(0));
        // Its page of the file as it was has none.
        rest(&mut m, 2000);
        let ask = problems_asked(&rest(&mut m, 2400))[0].0;
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        assert_eq!(lit(&m, 0, Some(0)).len(), 1);
        m.update(Action::DiffSide { pane, before: true }.sent_by(Origin::User));
        diff_rows(&mut m, pane, "let a\nlet old\nlet b");
        assert!(m.viewer(pane).unwrap().before && lit(&m, 0, Some(0)).is_empty());
    }

    #[test]
    fn a_diffs_read_leaves_the_marks_of_its_file_open_beside_it() {
        let mut m = with(&[APP]);
        diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        after(&mut m, "let a\nlet b\n", None);
        let (pane, _) = open(&mut m, DIFFED);
        read_text(&mut m, pane, DIFFED, "let a\nlet b\n", 2);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        rest(&mut m, 1000);
        let ask = problems_asked(&rest(&mut m, 1400))[0].0;
        faulty(&mut m, ask, vec![fault([0, 0], [0, 3], Level::Error)]);
        m.language.asks += 1;
        after(&mut m, "let a\nlet c\n", None);
        assert_eq!(wrong(&m, pane, 0), [(0..3, Level::Error)]);
    }

    #[test]
    fn a_diffs_uses_are_those_of_the_file_as_it_is_now() {
        let mut m = with(&[APP]);
        let pane = diffed(&mut m);
        placed(&mut m, DIFFED, APP, APP);
        after(&mut m, "let a\nlet b\n", None);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        let reads = |effects: &[Effect]| {
            effects.iter().find_map(|effect| match effect {
                Effect::LanguageRead { row, .. } => *row,
                _ => None,
            })
        };
        key(&mut m, "j", Origin::User);
        rest(&mut m, 1000);
        assert_eq!(reads(&rest(&mut m, 1000 + REST_MS)), Some((pane, 2)));
        let asked = after(&mut m, "let a\nlet b\n", Some(1));
        let (ask, byte) = uses_asked(&asked).unwrap();
        assert_eq!(byte, "let a\n".len());
        used(&mut m, ask, &[(0, [0, 3]), (1, [0, 3])]);
        let lit = |m: &Model, row: usize, line| m.language_uses(pane, row, line).to_vec();
        assert_eq!((lit(&m, 0, Some(0)), lit(&m, 2, Some(1))), (vec![0..3], vec![0..3]));
        assert!(lit(&m, 1, None).is_empty(), "a line removed");
        assert!(lit(&m, 1, Some(1)).is_empty(), "one that says something else");
        // Its file written since: asked anew. A read of its own number, as each has.
        m.language.asks += 1;
        after(&mut m, "let a\nlet c\n", None);
        assert!(lit(&m, 0, Some(0)).is_empty());
        rest(&mut m, 2000);
        assert_eq!(reads(&rest(&mut m, 2000 + REST_MS)), Some((pane, 2)));
        assert_eq!(uses_asked(&after(&mut m, "let a\nlet c\n", Some(1))), None);
        assert_eq!(m.uses_due(), None, "nor again");
        // Until its file says that line once more.
        m.language.asks += 1;
        after(&mut m, "let a\nlet b\n", None);
        assert_eq!(m.uses_due(), Some(0));
    }

    /// `A` typed into, its server ready.
    const OFF: &str = r#"{"editor": {"language_servers": {"typescript": "/ts7/tsc"}, "suggest_as_you_type": false},
        "language_repos": ["/code/app"]}"#;

    fn suggesting(settings: &str) -> Model {
        let mut m = with(&[APP]);
        if !settings.is_empty() {
            m.update(Action::SettingsRead { text: settings.into(), written: false }.sent_by(Origin::System));
        }
        typing(&mut m);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        m
    }

    fn answered(m: &mut Model, offers: &[&str]) {
        let (ask, offers) = (m.language.asks, offers.iter().map(|label| offer(label, None)).collect());
        step(m, Step::Offered { ask, said: Ok(offers) }, Origin::System);
    }

    #[test]
    fn a_word_begun_lists_what_may_finish_it_by_itself() {
        let mut m = suggesting("");
        typed(&mut m, " ");
        assert_eq!(m.language.asks, 0);
        key(&mut m, "left", Origin::User);
        typed(&mut m, "t");
        assert_eq!((m.language.asks, m.language_shown()), (1, None), "nothing is said while it is asked");
        typed(&mut m, "i");
        answered(&mut m, &["tide", "timid", "Tile", "until"]);
        assert_eq!((m.language.asks, labels(&m)), (1, vec!["tide", "timid", "Tile"]), "none a letter within begins");
        // None left: hidden, and its keys are the editor's; ⌫ brings it back.
        typed(&mut m, "x");
        assert_eq!(m.language_shown(), None);
        assert_eq!(m.language_key("escape"), None);
        key(&mut m, "backspace", Origin::User);
        assert_eq!(labels(&m), ["tide", "timid", "Tile"]);
        keys(&mut m, "enter");
        assert_eq!(text(&m), "tide let a\nlet b\n");
        // All of it typed, or nothing yet, ↵ is a line break; ⇥ takes one.
        typed(&mut m, ".");
        answered(&mut m, &["at"]);
        assert_eq!((labels(&m), m.language_key("enter")), (vec!["at"], None));
        assert_eq!(m.language_key("tab"), Some(Step::Take { row: 0 }));
        typed(&mut m, "a");
        assert_eq!(m.language_key("enter"), Some(Step::Take { row: 0 }));
        typed(&mut m, "t");
        assert_eq!(m.language_key("enter"), None);
        // Closed, it stays so for the word.
        keys(&mut m, "escape");
        let asks = m.language.asks;
        key(&mut m, "backspace", Origin::User);
        typed(&mut m, "t");
        assert_eq!((m.language_shown(), m.language.asks), (None, asks));
        // So it does closed at its `.`, or while it is asked, until the next one.
        for listed in [true, false] {
            typed(&mut m, ".");
            if listed {
                answered(&mut m, &["at"]);
            }
            keys(&mut m, "escape");
            let asks = m.language.asks;
            typed(&mut m, "a");
            assert_eq!((m.language_hover(), m.language.asks), (None, asks), "{listed}");
        }
        let asks = m.language.asks;
        // An answer that failed says nothing.
        typed(&mut m, ".");
        let ask = m.language.asks;
        step(&mut m, Step::Offered { ask, said: Err("no".into()) }, Origin::System);
        assert_eq!((ask, m.language_shown()), (asks + 1, None));
        for (what, of) in [("a spread's", "."), ("a number", "7"), ("a space", " ")] {
            typed(&mut m, of);
            assert_eq!(m.language.asks, ask, "{what}");
        }
    }

    #[test]
    fn a_list_that_came_by_itself_goes_with_its_word_and_comes_back_after_a_typo() {
        let mut m = suggesting("");
        typed(&mut m, " ");
        key(&mut m, "left", Origin::User);
        // Answered while nothing matches.
        typed(&mut m, "t");
        typed(&mut m, "x");
        answered(&mut m, &["tide", "until"]);
        assert_eq!(m.language_shown(), None);
        key(&mut m, "backspace", Origin::User);
        assert_eq!(labels(&m), ["tide"]);
        // No letter left: ⇥ and the arrows are the editor's, and the next one asks again.
        key(&mut m, "backspace", Origin::User);
        assert_eq!((m.language_shown(), m.language_key("tab"), m.language_key("down")), (None, None, None));
        typed(&mut m, "u");
        answered(&mut m, &["tide", "until"]);
        assert_eq!((labels(&m), m.language.asks), (vec!["until"], 2));
        // Turned off, it goes.
        m.update(Action::SettingsRead { text: OFF.into(), written: false }.sent_by(Origin::System));
        assert_eq!(m.language_hover(), None);
    }

    #[test]
    fn enter_breaks_the_line_after_an_offer_typed_whole_from_before_its_word() {
        let mut m = suggesting("");
        let from = |column| Some(Spot { file: A.into(), line: 0, column, utf16: true });
        typed(&mut m, " ");
        key(&mut m, "left", Origin::User);
        typed(&mut m, "o");
        typed(&mut m, ".");
        let optional = Offer { text: "?.at".into(), filter: ".at".into(), ..offer("at", from(1)) };
        let ask = m.language.asks;
        step(&mut m, Step::Offered { ask, said: Ok(vec![optional]) }, Origin::System);
        typed(&mut m, "a");
        assert_eq!(m.language_key("enter"), Some(Step::Take { row: 0 }));
        typed(&mut m, "t");
        assert_eq!((labels(&m), m.language_key("enter")), (vec!["at"], None));
        // `node:net`: its first letter is not the word's.
        typed(&mut m, " node:");
        typed(&mut m, "n");
        let ask = m.language.asks;
        step(&mut m, Step::Offered { ask, said: Ok(vec![offer("node:net", from(5))]) }, Origin::System);
        assert_eq!((labels(&m), m.language_key("enter")), (vec!["node:net"], Some(Step::Take { row: 0 })));
        typed(&mut m, "et");
        assert_eq!((labels(&m), m.language_key("enter")), (vec!["node:net"], None));
        // Not by a letter within it.
        keys(&mut m, "backspace backspace backspace");
        typed(&mut m, "e");
        let ask = m.language.asks;
        step(&mut m, Step::Offered { ask, said: Ok(vec![offer("node:net", from(5))]) }, Origin::System);
        assert_eq!(m.language_shown(), None);
    }

    /// `harbour` listed, its import the server's to say, and taken; the question asked of that.
    fn imported(m: &mut Model, typed_on: &str) -> u64 {
        let ask = m.language.asks;
        let offers = vec![Offer { adds: Some(7), ..offer("harbour", None) }];
        step(m, Step::Offered { ask, said: Ok(offers) }, Origin::System);
        let effects = m.update(Action::Language(Step::Take { row: 0 }).sent_by(Origin::User));
        let asks = |effect: &Effect| matches!(effect, Effect::LanguageAdds { ask: of, item: 7, .. } if *of == ask);
        assert!(effects.iter().any(asks), "{effects:?}");
        if !typed_on.is_empty() {
            typed(m, typed_on);
        }
        ask
    }

    fn added(m: &mut Model, ask: u64, revision: Revision) -> Vec<Effect> {
        let at = Spot { file: A.into(), line: 0, column: 0, utf16: true };
        let edits = vec![Edit { from: at.clone(), to: at, text: "import h\n".into() }];
        m.update(Action::Language(Step::Added { ask, revision, said: Ok(edits) }).sent_by(Origin::System))
    }

    fn at(m: &Model) -> usize {
        m.viewer(m.focused.unwrap()).unwrap().caret.as_ref().unwrap().head
    }

    #[test]
    fn an_offers_import_is_one_undo_with_its_word_or_after_more_its_own() {
        let mut m = with(&[APP]);
        typing(&mut m);
        typed(&mut m, " ");
        keys(&mut m, "left");
        let was = text(&m).to_string();
        typed(&mut m, "ha");
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "");
        let revision = m.revision_now(A).unwrap();
        // Of another text: nothing, and it was the answer.
        added(&mut m, ask, (revision.0, revision.1 + 1));
        added(&mut m, ask, revision);
        assert_eq!(text(&m), format!("harbour{was}"));
        keys(&mut m, "cmd-z");
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, ask, revision);
        let both = format!("import h\nharbour{was}");
        assert_eq!((text(&m), at(&m)), (both.as_str(), 16));
        keys(&mut m, "cmd-z");
        assert_eq!((text(&m), at(&m)), (format!("ha{was}").as_str(), 2));
        keys(&mut m, "cmd-shift-z");
        assert_eq!((text(&m), at(&m)), (both.as_str(), 16));
        keys(&mut m, "cmd-z");
        // Typed on since.
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "(");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, ask, revision);
        typed(&mut m, ")");
        assert_eq!(text(&m), format!("import h\nharbour(){was}"));
        keys(&mut m, "cmd-z cmd-z");
        assert_eq!(text(&m), format!("harbour({was}"));
    }

    #[test]
    fn an_import_leaves_the_rows_on_show_where_they_are() {
        let mut m = with(&[APP]);
        typing(&mut m);
        let pane = m.focused.unwrap();
        typed(&mut m, " ");
        keys(&mut m, "left");
        typed(&mut m, "ha");
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "");
        m.viewers.get_mut(&pane).unwrap().top = 1;
        let revision = m.revision_now(A).unwrap();
        let effects = added(&mut m, ask, revision);
        assert_eq!(m.viewer(pane).unwrap().top, 2);
        assert!(effects.contains(&Effect::ViewerScroll { pane, top: 2 }), "{effects:?}");
    }

    /// `ha` typed on a line of its own at the top, listed by itself.
    fn begun() -> Model {
        let mut m = suggesting("");
        typed(&mut m, "\n");
        keys(&mut m, "up");
        typed(&mut m, "h");
        typed(&mut m, "a");
        m
    }

    /// `text` typed, then `snippet` taken for the word at its end.
    fn filled(m: &mut Model, before: &str, snippet: &str, edits: Vec<Edit>) {
        typing(m);
        for letter in before.split_inclusive(|_| true) {
            typed(m, letter);
        }
        let (text, stops) = crate::snippet::parse(snippet);
        let word = &before[name_start(before)..];
        offered(m, 1, vec![Offer { text, stops, edits, ..offer(word, None) }]);
        key(m, "tab", Origin::User);
    }

    #[test]
    fn a_snippets_stops_are_gone_to_by_tab_and_it_is_one_undo() {
        let mut m = with(&[APP]);
        filled(&mut m, "  s", "sail(${1:to}, $2) {\n    $0\n}", Vec::new());
        let was = text(&m).to_string();
        assert!(was.starts_with("  sail(to, ) {\n    \n  }"), "in the line's indent, by the file's: {was:?}");
        let pane = m.focused.unwrap();
        let selected = |m: &Model| m.viewer(pane).unwrap().caret.as_ref().unwrap().selection();
        assert_eq!((selected(&m), m.language_stops(pane, 0)), (7..9, vec![7..9, 11..11]));
        // Over what it held; the others move with it.
        typed(&mut m, "x");
        typed(&mut m, "yz");
        keys(&mut m, "tab");
        assert_eq!(selected(&m), 12..12);
        typed(&mut m, "w");
        keys(&mut m, "shift-tab");
        assert_eq!(selected(&m), 7..10);
        assert_eq!(m.language_key("shift-tab"), Some(Step::Stop { back: true }), "none before: it stays");
        keys(&mut m, "shift-tab");
        assert_eq!(selected(&m), 7..10);
        keys(&mut m, "tab tab");
        assert_eq!(&text(&m)[..selected(&m).start], "  sail(xyz, w) {\n    ");
        // The last: ⇥ is an indent again.
        assert_eq!((m.language_key("tab"), m.language_stops(pane, 0)), (None, Vec::new()));
        keys(&mut m, "cmd-z cmd-z cmd-z");
        assert!(text(&m).starts_with("  s") && !text(&m).contains("sail"), "{:?}", text(&m));
    }

    #[test]
    fn stops_end_at_escape_or_with_the_caret_elsewhere() {
        for leaves in ["escape", "cmd-right", "cmd-z", "up"] {
            let mut m = with(&[APP]);
            filled(&mut m, "\nt", "title=\"$1\"", Vec::new());
            typed(&mut m, "a");
            keys(&mut m, "left right");
            assert_eq!(m.language_key("tab"), Some(Step::Stop { back: false }), "within it");
            keys(&mut m, leaves);
            // The letter typed undone, it is still in its stop.
            if leaves == "cmd-z" {
                assert!(m.language_key("tab").is_some());
                keys(&mut m, leaves);
            }
            assert_eq!(m.language_key("tab"), None, "{leaves}");
        }
        // A client's ⇥ goes to none.
        let mut m = with(&[APP]);
        filled(&mut m, "t", "title=\"$1\"", Vec::new());
        let was = at(&m);
        key(&mut m, "tab", Origin::Socket);
        assert_eq!(at(&m), was);
    }

    #[test]
    fn a_list_at_a_stop_leaves_tab_the_next_until_it_would_finish_something() {
        let mut m = suggesting("");
        let (text, stops) = crate::snippet::parse("t={$1}");
        typed(&mut m, " ");
        keys(&mut m, "left");
        offered(&mut m, 1, vec![Offer { text, stops, ..offer("t", None) }]);
        keys(&mut m, "enter");
        typed(&mut m, "a");
        answered(&mut m, &["a", "ab"]);
        assert_eq!((labels(&m), m.language_key("tab")), (vec!["a", "ab"], Some(Step::Stop { back: false })));
        keys(&mut m, "down");
        assert_eq!(m.language_key("tab"), Some(Step::Take { row: 1 }));
        keys(&mut m, "escape");
        assert_eq!((m.language_key("tab"), labels(&m).len()), (Some(Step::Stop { back: false }), 0), "the list alone");
        keys(&mut m, "escape");
        assert_eq!(m.language_key("tab"), None);
    }

    #[test]
    fn a_word_or_an_import_taken_at_a_stop_leaves_the_others() {
        let mut m = with(&[APP]);
        filled(&mut m, "f", "f($1, $2)", Vec::new());
        typed(&mut m, "h");
        offered(&mut m, 2, vec![Offer { adds: Some(7), ..offer("harbour", None) }]);
        keys(&mut m, "tab");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, 2, revision);
        keys(&mut m, "tab");
        assert_eq!(&text(&m)[..at(&m)], "import h\nf(harbour, ");
    }

    #[test]
    fn a_snippets_import_comes_though_its_stop_is_filled_and_is_above_one_at_its_start() {
        let mut m = with(&[APP]);
        typing(&mut m);
        typed(&mut m, "l");
        let (body, stops) = crate::snippet::parse("load($1)");
        offered(&mut m, 1, vec![Offer { text: body, stops, adds: Some(7), ..offer("l", None) }]);
        keys(&mut m, "tab");
        typed(&mut m, "c");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, 1, revision);
        assert!(text(&m).starts_with("import h\nload(c)"), "{:?}", text(&m));
        let mut m = with(&[APP]);
        let top = Spot { file: A.into(), line: 0, column: 0, utf16: true };
        filled(&mut m, "l", "${1:load}()", vec![Edit { from: top.clone(), to: top, text: "import C\n".into() }]);
        typed(&mut m, "x");
        assert!(text(&m).starts_with("import C\nx()"), "{:?}", text(&m));
    }

    #[test]
    fn a_file_read_again_has_no_stops() {
        let mut m = with(&[APP]);
        filled(&mut m, "f", "f($1, éé$2)", Vec::new());
        let pane = m.focused.unwrap();
        let saves = key(&mut m, "cmd-s", Origin::User);
        let save = saves.iter().find_map(|effect| match effect {
            Effect::SaveFile { save, .. } => Some(*save),
            _ => None,
        });
        let saved = crate::caret::Saved::Written { stamp: Some([2, 0, 0]) };
        m.update(Action::ViewerSaved { file: A.into(), save: save.unwrap(), saved }.sent_by(Origin::System));
        assert_eq!(m.language_stops(pane, 0).len(), 3, "saved, they stay");
        let (path, text) = (A.to_string(), std::sync::Arc::from("f(é"));
        let read = Action::ViewerText { pane, path: path.clone(), file: path, text, stamp: Some([3, 0, 0]) };
        m.update(read.sent_by(Origin::System));
        assert_eq!((m.language_key("tab"), m.language_stops(pane, 0).len()), (None, 0));
    }

    #[test]
    fn stops_stay_under_the_sneak_labels_and_never_split_a_letter() {
        let mut m = with(&[APP]);
        filled(&mut m, "f", "f(${1:a}\u{301}b, $2)", Vec::new());
        typed(&mut m, "x");
        assert!(text(&m).contains("a\u{301}b"), "{:?}", text(&m));
        let (source, frame) = (crate::ax::Source::Own { id: "a".into() }, crate::ax::Frame::new(0., 0., 9., 9.));
        let label = crate::ax::Target { source, frame, clip: None, key: None, beside: false };
        m.update(Action::SneakEnter { targets: vec![label] }.sent_by(Origin::User));
        assert_eq!(m.mode(), Mode::Sneak);
        m.update(Action::LeaveSneak.sent_by(Origin::User));
        assert_eq!(m.language_key("tab"), Some(Step::Stop { back: false }));
    }

    #[test]
    fn a_snippets_import_is_one_undo_with_it_and_its_stops_move() {
        let mut m = with(&[APP]);
        let spot = |line, column| Spot { file: A.into(), line, column, utf16: true };
        let edits = vec![
            Edit { from: spot(0, 0), to: spot(0, 0), text: "import C\n".into() },
            Edit { from: spot(1, 0), to: spot(1, 6), text: String::new() },
        ];
        filled(&mut m, "\nasync l", "async load($1) {}", edits);
        assert!(text(&m).starts_with("import C\n\nasync load() {}"), "{:?}", text(&m));
        assert_eq!(&text(&m)[..at(&m)], "import C\n\nasync load(");
        typed(&mut m, "c");
        keys(&mut m, "tab");
        assert_eq!(&text(&m)[..at(&m)], "import C\n\nasync load(c) {}");
        keys(&mut m, "cmd-z cmd-z");
        assert_eq!(&text(&m)[..at(&m)], "\nasync l");
    }

    #[test]
    fn vims_insert_fills_a_snippet_in_and_escape_ends_it() {
        let mut m = vim(APP);
        open(&mut m, A);
        placed(&mut m, A, APP, APP);
        keys(&mut m, "i");
        typed(&mut m, "t");
        let (body, stops) = crate::snippet::parse("t(${1:a}) $0;");
        offered(&mut m, 1, vec![Offer { text: body, stops, ..offer("t", None) }]);
        keys(&mut m, "tab");
        typed(&mut m, "b");
        keys(&mut m, "tab");
        typed(&mut m, "c");
        assert!(text(&m).starts_with("t(b) c;"), "{:?}", text(&m));
        keys(&mut m, "escape u u u");
        assert!(!text(&m).starts_with("t("), "{:?}", text(&m));
        // Esc in a stop: Normal, where ⇥ goes to none.
        keys(&mut m, "i");
        typed(&mut m, "t");
        let (body, stops) = crate::snippet::parse("t($1)");
        offered(&mut m, 2, vec![Offer { text: body, stops, ..offer("t", None) }]);
        keys(&mut m, "tab");
        assert_eq!(m.language_key("tab"), Some(Step::Stop { back: false }));
        keys(&mut m, "escape");
        assert_eq!(m.language_key("tab"), None);
    }

    #[test]
    fn a_word_undone_or_changed_since_imports_nothing() {
        let mut m = begun();
        let ask = imported(&mut m, "");
        keys(&mut m, "cmd-z");
        let (was, revision) = (text(&m).to_string(), m.revision_now(A).unwrap());
        added(&mut m, ask, revision);
        assert_eq!(text(&m), was);
        keys(&mut m, "cmd-shift-z");
        assert!(text(&m).starts_with("harbour\n"), "it is done again");
        // Backwards, or one over another: none.
        for ranges in [&[[3, 1]][..], &[[0, 3], [2, 4]]] {
            let mut m = begun();
            let ask = imported(&mut m, "");
            let (was, revision) = (text(&m).to_string(), m.revision_now(A).unwrap());
            let spot = |column| Spot { file: A.into(), line: 0, column, utf16: true };
            let edit = |[from, to]: &[u32; 2]| Edit { from: spot(*from), to: spot(*to), text: "x".into() };
            let said = Ok(ranges.iter().map(edit).collect());
            step(&mut m, Step::Added { ask, revision, said }, Origin::System);
            assert_eq!(text(&m), was);
        }
        // Failed: said, the word stays.
        let mut m = begun();
        let ask = imported(&mut m, "");
        let revision = m.revision_now(A).unwrap();
        let said = Step::Added { ask, revision, said: Err("no".into()) };
        let failed = Effect::Failed { text: "harbour was not imported. TypeScript's server: no".into() };
        let effects = m.update(Action::Language(said).sent_by(Origin::System));
        assert!(effects.contains(&failed), "{effects:?}");
        assert!(text(&m).starts_with("harbour\n"));
        let mut m = begun();
        imported(&mut m, "");
        let ended = Step::Ended { repo: APP.into(), why: "no".into() };
        let effects = m.update(Action::Language(ended).sent_by(Origin::System));
        assert!(effects.contains(&failed), "its server stopped: {effects:?}");
    }

    #[test]
    fn an_import_after_more_is_undone_with_the_caret_where_it_was() {
        let mut m = begun();
        let ask = imported(&mut m, "(");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, ask, revision);
        assert_eq!(at(&m), 17);
        keys(&mut m, "cmd-z");
        assert_eq!((at(&m), &text(&m)[..9]), (8, "harbour(\n"));
        keys(&mut m, "cmd-shift-z");
        assert_eq!((at(&m), &text(&m)[..9]), (17, "import h\n"));
    }

    #[test]
    fn a_list_beside_an_import_added_stays_and_what_is_asked_is_asked_again() {
        for answered_first in [true, false] {
            let mut m = begun();
            let ask = imported(&mut m, ".");
            let from = Spot { file: A.into(), line: 0, column: 7, utf16: true };
            let optional = || Offer { text: "?.at".into(), filter: ".at".into(), ..offer("at", Some(from.clone())) };
            let members = m.language.asks;
            if answered_first {
                step(&mut m, Step::Offered { ask: members, said: Ok(vec![optional()]) }, Origin::System);
                assert_eq!(labels(&m), ["at"]);
            }
            let revision = m.revision_now(A).unwrap();
            let effects = added(&mut m, ask, revision);
            let again = effects.iter().any(|effect| matches!(effect, Effect::LanguageAsk { byte: 17, .. }));
            assert_eq!((again, m.language.asks), (!answered_first, members + u64::from(!answered_first)));
            if answered_first {
                keys(&mut m, "tab");
                assert!(text(&m).starts_with("import h\nharbour?.at\n"), "{}", text(&m));
            }
        }
    }

    #[test]
    fn an_import_goes_before_the_carets_and_rows_at_its_place() {
        let mut m = begun();
        let one = m.focused.unwrap();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        open(&mut m, A);
        let other = m.focused.unwrap();
        assert_ne!(one, other);
        m.update(Action::Focus { pane: one }.sent_by(Origin::User));
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "");
        m.viewers.get_mut(&other).unwrap().top = 1;
        m.viewers.get_mut(&other).unwrap().caret = Some(crate::caret::Caret::at(8));
        let place = Spot { file: A.into(), line: 1, column: 0, utf16: true };
        let edits = vec![Edit { from: place.clone(), to: place, text: "import h\n".into() }];
        let revision = m.revision_now(A).unwrap();
        step(&mut m, Step::Added { ask, revision, said: Ok(edits) }, Origin::System);
        let view = m.viewer(other).unwrap();
        assert_eq!((view.top, view.caret.as_ref().unwrap().head), (2, 17));
        assert_eq!((at(&m), &text(&m)[..17]), (7, "harbour\nimport h\n"));
    }

    #[test]
    fn what_is_in_scope_comes_before_an_import_that_matches_as_well() {
        let mut m = begun();
        let ask = m.language.asks;
        let offers = vec![Offer { adds: Some(0), ..offer("harbour", None) }, offer("harvest", None)];
        step(&mut m, Step::Offered { ask, said: Ok(offers) }, Origin::System);
        assert_eq!(labels(&m), ["harvest", "harbour"]);
    }

    #[test]
    fn an_import_in_vims_insert_is_its_step_and_not_repeated() {
        let mut m = vim(APP);
        typing(&mut m);
        let was = text(&m).to_string();
        keys(&mut m, "O");
        typed(&mut m, "ha");
        key(&mut m, "ctrl-space", Origin::User);
        let ask = imported(&mut m, "");
        let revision = m.revision_now(A).unwrap();
        added(&mut m, ask, revision);
        typed(&mut m, "(");
        assert_eq!(text(&m), format!("import h\nharbour(\n{was}"));
        keys(&mut m, "escape .");
        assert_eq!(text(&m), format!("import h\nharbour(\nharbour(\n{was}"));
        keys(&mut m, "u u");
        assert_eq!(text(&m), was);
    }

    #[test]
    fn nothing_is_listed_by_itself_for_a_client_where_it_is_off_or_none_is_ready() {
        let types = |m: &mut Model, origin| {
            let input = crate::caret::Input::Type { text: "t".into(), over: None, mark: false };
            m.update(Action::ViewerInput { input, at: 0 }.sent_by(origin));
            m.language.asks
        };
        let mut m = suggesting("");
        assert_eq!(types(&mut m, Origin::User), 0, "before a word");
        let (user, client) = (Origin::User, Origin::Socket);
        for (settings, ready, origin, want) in
            [("", true, user, 1), ("", true, client, 0), ("", false, user, 0), (OFF, true, user, 0)]
        {
            let mut m = suggesting(settings);
            typed(&mut m, " ");
            key(&mut m, "left", Origin::User);
            if !ready {
                step(&mut m, Step::At { repo: APP.into(), at: Doing::Starting }, Origin::System);
            }
            assert_eq!(types(&mut m, origin), want, "{settings} {ready} {origin:?}");
        }
    }

    #[test]
    fn esc_leaves_vims_insert_with_a_list_that_came_by_itself() {
        let mut m = vim(APP);
        typing(&mut m);
        step(&mut m, Step::At { repo: APP.into(), at: Doing::Ready }, Origin::System);
        keys(&mut m, "O");
        typed(&mut m, "t");
        answered(&mut m, &["tide"]);
        assert_eq!(labels(&m), ["tide"]);
        keys(&mut m, "escape");
        let mode = m.viewer_mode(m.focused.unwrap());
        assert_eq!((mode, m.language_hover()), (Some(crate::vim_edit::Mode::Normal), None));
    }
}
