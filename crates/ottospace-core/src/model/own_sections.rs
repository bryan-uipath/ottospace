//! Sections of the left rail that `config.ts`, or `config.builtins.ts`, registers (`section` in `taloplex.ts`). The file
//! gives rows; Taloplex draws them, so keys, folding and look are every section's. `rows` runs while its section is open
//! (`Effect::ConfigTsRows`), and once at the start for Taloplex's own, so a first opening has its rows; never else at rest. Titles and rows are the user's words: never in the state. Design:
//! `docs/ai/config-ts/section.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::config_ts::Step;
use super::{Action, Effect, Model, Section};
use crate::ax::truncate;
use crate::edit::Field;
use crate::features::Feature;
use crate::inline_input::InlineInput;
use crate::layout::Axis;
use crate::list::{ListGroup, ListRow};
use crate::projects::{Listed, READ_EVERY_MS};
use crate::row_menu::MenuOf;
use crate::runner::RunnerId;
use crate::spoken::one_line;
use crate::tasks::TaskId;

/// The most sections and rows kept, and the longest texts: what a run says is input.
const MOST: usize = 8;
pub const MOST_ROWS: usize = 3000;
pub(super) const TITLE: usize = 80;
pub(super) const TEXT: usize = 300;
/// Two full paths and a description, as a linked skill's.
const HOVER: usize = 4000;

/// A section as registered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnSection {
    pub title: String,
    pub icon: Icon,
    /// What it says with no row.
    #[serde(default)]
    pub empty: String,
    /// Its header's +; and its rows while it has none.
    #[serde(default)]
    pub actions: Vec<Offer>,
}

/// What the user may do with a row, a heading or a section: an item of its menu, one with an icon on its hover too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub title: String,
    pub icon: Option<OfferIcon>,
    pub open: Option<String>,
    pub press: Option<Act>,
    /// A line typed first, given to `press` last.
    pub input: Option<Input>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferIcon {
    Plus,
    File,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Input {
    /// What the empty field says.
    pub hint: String,
    /// What it starts with.
    pub text: String,
    /// The next one is typed after it.
    pub again: bool,
}

/// The most actions of one row, and the longest line typed for one.
const MOST_OFFERS: usize = 8;
const TYPED: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Book,
    Clock,
    Folder,
    Robot,
    Web,
    #[serde(other)]
    List,
}

/// A row as `rows` gives it; with `rows` of its own, a heading.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Row {
    pub title: String,
    /// What it is from one read to the next, where its title does not say: two repositories of one name.
    pub key: Option<String>,
    pub detail: Option<String>,
    pub hover: Option<String>,
    pub icon: Option<RowIcon>,
    pub tone: Option<Tone>,
    /// What a click opens: a file by its full path, a folder by one that ends in `/`, or a web page.
    pub open: Option<String>,
    /// What a click runs, where it opens nothing.
    pub press: Option<Act>,
    /// Its menu (⋯, a right click).
    pub actions: Vec<Offer>,
    /// The agents it is of, by `RunnerSpec::name`: drawn as their icons. One not known is left out.
    pub runners: Vec<String>,
    pub rows: Option<Vec<Row>>,
    /// A heading that is closed until the user opens it.
    pub folded: bool,
    /// Its `rows` are not given until it is open (`unfolded`): `"later"` in the file.
    pub later: bool,
    /// How many it says it holds, if not its rows.
    pub count: Option<usize>,
    /// A box before its title, ticked or not.
    pub check: Option<bool>,
    /// At its end, in order: `MOST_FACTS`.
    pub facts: Vec<Fact>,
    /// A task instead, drawn by Taloplex: no other field counts.
    pub task: Option<TaskId>,
}

/// A function of the section's `run`, by name, or a call of Taloplex's, and what it is given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Act {
    pub run: String,
    pub call: Option<Call>,
    pub with: Vec<serde_json::Value>,
}

/// What a press may ask of Taloplex itself, at once: no run of bun between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Call {
    /// The new-task box, of a `project` and with `text` if given.
    #[serde(rename = "tasks.new")]
    TasksNew,
    /// An explorer of `folder`, in a workspace called `workspace` if given, with `file` beside it.
    #[serde(rename = "explorer.open")]
    ExplorerOpen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub text: String,
    pub icon: Option<FactIcon>,
    pub tone: Option<FactTone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactIcon {
    Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactTone {
    Warning,
    NeedsYou,
    Error,
}

const MOST_FACTS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowIcon {
    Link,
    Web,
    Folder,
    Robot,
    Emoji(String),
    /// The icon of this file name's kind.
    File(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Dim,
    Error,
}

/// The deepest a heading is, as a folder in a folder (`docs/ai/ui.md`, "Nested").
const DEEPEST: usize = 8;

/// A row, flat, its texts cleaned.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What it is from one read to the next: the keys, else titles, down to it.
    pub key: String,
    /// Its own key, else its title: what the file is told is open.
    own: String,
    /// What its fold is kept by: its own key, so it holds under another heading too; else `key`.
    fold: String,
    /// How many headings it is under.
    pub depth: usize,
    /// A heading, which folds: how many rows it holds, an `entry` counted as one.
    pub count: Option<usize>,
    /// A row that unfolds, not a name over rows: it has an icon, a fact or a detail. It counts as one, and says no count.
    entry: bool,
    /// Its rows come once it is open.
    later: bool,
    /// The count is one to say: of a heading whose rows are all there, or the file said it.
    pub counted: bool,
    /// It starts folded.
    pub folded: bool,
    pub check: Option<bool>,
    pub facts: Vec<Fact>,
    pub task: Option<TaskId>,
    pub title: String,
    pub detail: Option<String>,
    pub hover: Option<String>,
    pub icon: Option<RowIcon>,
    pub tone: Option<Tone>,
    pub open: Option<String>,
    press: Option<Act>,
    pub actions: Vec<Offer>,
    pub runners: Vec<RunnerId>,
}

/// A section that is there now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown<'a> {
    /// Its number in `Section::Own`: its title's, the same for as long as Taloplex runs.
    pub id: u16,
    pub section: &'a OwnSection,
    pub built_in: bool,
}

/// What a read is of: another one is due when any of it changes. A line being typed is of it too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Of {
    pub id: u16,
    hash: Option<String>,
    folder: Option<String>,
}

#[derive(Debug)]
struct Asked {
    of: Of,
    ask: u64,
    /// What was open then, as the file was told.
    unfolded: Vec<String>,
    /// The `#` names as they were then, kept if the file asked for them (`projects.list`).
    names: Option<Vec<Listed>>,
    /// When it answered (ms).
    ended: Option<u64>,
}

/// A row that changed what it asked for is read again no sooner than this after the last read.
const AGAIN_MS: u64 = 1_000;

/// The one of Taloplex's own that is there with the `config_ts` flag alone, until it takes the place of Rust's Projects.
const TRIED: &str = "Projects (config.ts)";

#[derive(Debug, Default)]
struct Held {
    lines: Vec<Line>,
    /// The workspace's folder the lines are of.
    folder: Option<String>,
    /// The text that gave them, none for Taloplex's own: one of the user's may take its title.
    hash: Option<String>,
    /// Why the last read failed: the lines are those of the one before.
    failed: Option<String>,
}

/// A press that runs, or waits for the one before it: a section's file is written by one run at a time.
#[derive(Debug)]
struct Press {
    id: u16,
    hash: Option<String>,
    /// The workspace's folder as it was pressed: its run is told of that one.
    folder: Option<String>,
    /// Its row (none: the section's own), and for a box whether it was ticked, and is now.
    key: Option<String>,
    was: Option<bool>,
    done: Option<bool>,
    act: Act,
    /// The field its last argument was typed in, and that line: it comes back if the run fails.
    typed: Option<InlineInput>,
}

#[derive(Debug, Default)]
pub(crate) struct OwnSections {
    /// Each title there was, at its number.
    titles: Vec<String>,
    held: BTreeMap<u16, Held>,
    /// Each heading the user folded (true) or opened, by its section and key: a later read's `folded` changes none.
    folds: BTreeMap<(u16, String), bool>,
    asked: Option<Asked>,
    asks: u64,
    /// The first one runs.
    presses: std::collections::VecDeque<Press>,
    /// The boxes the user pressed since the section opened: one ticked stays, to untick, where the file no longer gives it.
    ticked: BTreeSet<(u16, String)>,
}

/// `all` as kept: the first `MOST`, cut and on one line.
pub(super) fn registered(all: Vec<OwnSection>) -> Vec<OwnSection> {
    let kept = |OwnSection { title, icon, empty, actions }| OwnSection {
        title: truncate(&one_line(&title), TITLE),
        icon,
        empty: truncate(&one_line(&empty), TEXT),
        actions: offers(actions),
    };
    all.into_iter().take(MOST).map(kept).collect()
}

/// `all` as kept: each does one thing, and has a title.
fn offers(all: Vec<Offer>) -> Vec<Offer> {
    let kept = |offer: Offer| Offer {
        title: truncate(&one_line(&offer.title), TITLE),
        open: offer.open.filter(|open| opens(open)),
        input: offer.input.map(|input| Input {
            hint: truncate(&one_line(&input.hint), TITLE),
            text: one_line(&input.text),
            ..input
        }),
        ..offer
    };
    let good = |offer: &Offer| !offer.title.is_empty() && (offer.open.is_some() || offer.press.is_some());
    all.into_iter().map(kept).filter(good).take(MOST_OFFERS).collect()
}

/// Those that come with Taloplex (`ours`), one of the user's of the same title in its place, then the user's others; each
/// with whether it is built in.
pub(super) fn placed<'a, T>(
    theirs: &'a [T],
    ours: &'a [T],
    same: impl Fn(&T, &T) -> bool + Copy + 'a,
) -> impl Iterator<Item = (&'a T, bool)> {
    let placed = ours.iter().map(move |our| match theirs.iter().find(|own| same(own, our)) {
        Some(own) => (own, false),
        None => (our, true),
    });
    placed.chain(theirs.iter().filter(move |own| !ours.iter().any(|our| same(own, our))).map(|own| (own, false)))
}

/// A number, its place in `titles`, for each of `new` that has none.
pub(super) fn number(titles: &mut Vec<String>, new: Vec<String>) {
    for title in new {
        if !titles.contains(&title) && titles.len() <= u16::MAX as usize {
            titles.push(title);
        }
    }
}

/// A hover's `text` cut to 12 lines and `HOVER`, each cleaned.
pub(super) fn lines_of(text: &str) -> String {
    let all: Vec<String> = text.lines().take(12).map(one_line).collect();
    truncate(&all.join("\n"), HOVER)
}

/// `rows` flat; a heading too deep is left out (`taloplex.ts` refuses it).
fn flat(rows: Vec<Row>) -> Vec<Line> {
    fn add(rows: Vec<Row>, over: &[&str], lines: &mut Vec<Line>, keys: &mut std::collections::HashMap<String, usize>) {
        for row in rows {
            let task = row.task;
            let title = task.map_or_else(|| truncate(&one_line(&row.title), TEXT), |id| format!("task {id}"));
            let depth = over.len();
            if row.rows.is_some() && depth >= DEEPEST {
                continue;
            }
            if lines.len() >= MOST_ROWS {
                return;
            }
            // Two of one title are two rows.
            let own = row.key.as_deref().unwrap_or(if task.is_some() { &title } else { &row.title });
            let named = [over, &[own]].concat().join("\u{1f}");
            let seen = keys.entry(named.clone()).or_default();
            *seen += 1;
            let key = if *seen == 1 { named } else { format!("{named}\u{1f}\u{1f}{seen}") };
            let at = lines.len();
            let heads = row.rows.is_some();
            let facts = row.facts.into_iter().take(MOST_FACTS);
            let facts: Vec<Fact> =
                facts.map(|fact| Fact { text: truncate(&one_line(&fact.text), TITLE), ..fact }).collect();
            let entry = heads && (row.detail.is_some() || row.icon.is_some() || !facts.is_empty());
            lines.push(Line {
                key: key.clone(),
                own: own.to_string(),
                fold: row.key.clone().unwrap_or_else(|| key.clone()),
                depth,
                count: row.rows.as_ref().map(|_| 0),
                entry,
                later: heads && row.later,
                counted: row.count.is_some() || !(row.later || entry),
                folded: row.folded,
                check: row.check.filter(|_| !heads),
                facts,
                task,
                title,
                detail: row.detail.map(|text| truncate(&one_line(&text), TITLE)),
                hover: row.hover.map(|text| lines_of(&text)),
                icon: row.icon,
                tone: row.tone,
                open: row.open.filter(|open| opens(open)),
                press: row.press.filter(|_| !heads),
                actions: offers(row.actions),
                runners: RunnerId::ALL.into_iter().filter(|id| row.runners.iter().any(|of| of == id.name())).collect(),
            });
            if let Some(rows) = row.rows {
                add(rows, &[over, &[key.as_str()]].concat(), lines, keys);
                // Of those in it: a row that unfolds is one, a heading is what it holds.
                let in_it = lines[at + 1..].iter().filter(|line| line.depth == depth + 1);
                let count = in_it.map(|line| if line.entry { 1 } else { line.count.unwrap_or(1) });
                let count = count.fold(0, usize::saturating_add);
                lines[at].count = Some(row.count.unwrap_or(count));
            }
        }
    }
    let mut lines = Vec::new();
    add(rows, &[], &mut lines, &mut Default::default());
    lines
}

fn opens(open: &str) -> bool {
    crate::viewer::sound(open) || web(open)
}

fn web(open: &str) -> bool {
    matches!(crate::links::target(open, None), Some(crate::links::Target::Web(_)))
}

/// Puts the row at `at` of `was` back in `now`, after the row it followed there, under its heading, which comes back with
/// it: where it is now.
fn put_back(was: &[Line], now: &mut Vec<Line>, at: usize) -> usize {
    if let Some(at) = now.iter().position(|line| line.key == was[at].key) {
        return at;
    }
    let depth = was[at].depth;
    let head = was[..at].iter().rposition(|line| line.depth < depth);
    let under = match head {
        Some(head) => put_back(was, now, head) + 1,
        None => 0,
    };
    let end = |from: usize, deep: usize| from + now[from..].iter().take_while(|line| line.depth > deep).count();
    let before = was[head.map_or(0, |head| head + 1)..at].iter().rev().filter(|line| line.depth == depth);
    let place = before.filter_map(|line| now.iter().position(|of| of.key == line.key)).next();
    let place = place.map_or(under, |place| end(place + 1, depth));
    // It counts what the file gives.
    let count = was[at].count.map(|_| 0);
    now.insert(place, Line { count, ..was[at].clone() });
    place
}

impl Model {
    /// The sections there are now: those that come with Taloplex, one of the user's of the same title in its place, then
    /// the user's others.
    pub fn own_sections<'a>(&'a self) -> Vec<Shown<'a>> {
        let (theirs, ours) = (self.config_ts_sections(), self.config_ts_sections_built_in());
        let id = |title: &str| self.own.titles.iter().position(|known| known == title);
        let shown = |(section, built_in): (&'a OwnSection, bool)| {
            Some(Shown { id: u16::try_from(id(&section.title)?).ok()?, section, built_in })
        };
        let tried = self.features.on(Feature::ConfigTs);
        let all = placed(theirs, ours, |a, b| a.title == b.title);
        all.filter(|(own, built_in)| tried || !built_in || own.title != TRIED).filter_map(shown).collect()
    }

    pub fn own_section(&self, id: u16) -> Option<Shown<'_>> {
        self.own_sections().into_iter().find(|own| own.id == id)
    }

    /// The name of `section`, as its cell's tooltip and its list's head.
    pub fn section_title(&self, section: Section) -> &str {
        match section {
            Section::Own(id) => self.own_section(id).map_or("", |own| own.section.title.as_str()),
            _ => section.label(),
        }
    }

    /// Its lines as drawn: none under a folded heading.
    pub fn own_lines(&self, id: u16) -> Vec<&Line> {
        // The depth of the folded heading the lines are in, if any.
        let mut within: Option<usize> = None;
        let lines = self.own_held(id).map_or(&[][..], |held| &held.lines);
        lines
            .iter()
            .filter(|line| {
                if within.is_some_and(|depth| line.depth > depth) {
                    return false;
                }
                within = (line.count.is_some() && self.own_folded(id, line)).then_some(line.depth);
                // A task gone or done since the read is not open.
                line.task.is_none_or(|id| self.tasks.get(id).is_some_and(|task| task.undone()))
            })
            .collect()
    }

    /// Whether the heading `line` is folded: as the user left it, else as it starts.
    pub fn own_folded(&self, id: u16, line: &Line) -> bool {
        self.own.folds.get(&(id, line.fold.clone())).copied().unwrap_or(line.folded)
    }

    /// Turns the heading `key` over from how it is shown.
    pub(super) fn own_fold(&mut self, id: u16, key: &str) {
        let line = self.own_held(id).and_then(|held| held.lines.iter().find(|line| line.key == key));
        if let Some((fold, folded)) = line.map(|line| (line.fold.clone(), self.own_folded(id, line))) {
            self.own.folds.insert((id, fold), !folded);
        }
    }

    /// What is open in it, as its file is told: each heading there by its own key or title, and what the user opened in
    /// one that is closed now, or not read yet.
    fn own_unfolded(&self, id: u16) -> Vec<String> {
        let lines = self.own_held(id).map_or(&[][..], |held| &held.lines);
        let there = lines.iter().filter(|line| line.count.is_some() && !self.own_folded(id, line));
        let opened =
            self.own.folds.iter().filter(|((of, key), folded)| *of == id && !**folded && !key.contains('\u{1f}'));
        let all = there.map(|line| &line.own).chain(opened.map(|((_, key), _)| key));
        all.collect::<std::collections::BTreeSet<_>>().into_iter().take(MOST_ROWS).cloned().collect()
    }

    /// A heading on show is open and its rows were not asked for. At once if the user opened it; one that came open waits, as
    /// a file may give another name at each read.
    fn own_lacks(&self, asked: &Asked, since: u64) -> bool {
        let id = asked.of.id;
        let due = |line: &Line| since >= AGAIN_MS || self.own.folds.contains_key(&(id, line.fold.clone()));
        let open =
            |line: &Line| line.later && !self.own_folded(id, line) && !asked.unfolded.contains(&line.own) && due(line);
        self.own_lines(id).into_iter().any(open)
    }

    /// Why its last read failed; and whether one was answered at all.
    pub fn own_read(&self, id: u16) -> (Option<&str>, bool) {
        let held = self.own_held(id);
        (held.and_then(|held| held.failed.as_deref()), held.is_some())
    }

    fn own_held(&self, id: u16) -> Option<&Held> {
        self.own.held.get(&id)
    }

    pub(super) fn own_list_rows(&self, id: u16) -> Vec<ListRow> {
        let row = |line: &Line| match line.count {
            Some(_) => ListRow::Group(ListGroup::Own(id, line.key.clone())),
            None => line.task.map_or_else(|| ListRow::Own(line.key.clone()), ListRow::Task),
        };
        self.own_lines(id).into_iter().map(row).collect()
    }

    /// A click or ↵ on the row `key`: what it opens or runs.
    pub fn own_open(&self, key: &str, axis: Axis) -> Option<Action> {
        let Some(Section::Own(id)) = self.sidebar() else { return None };
        let line = self.own_held(id)?.lines.iter().find(|line| line.key == key)?;
        let key = line.key.clone();
        self.own_opens(id, line).then_some(Action::ConfigTs(Step::RowOpen { key, axis }))
    }

    /// Whether a click on `line` does anything: none of the workspace before, whose rows stay up while this one's are read,
    /// nor a press of a text before, whose functions may be others now.
    pub fn own_opens(&self, id: u16, line: &Line) -> bool {
        line.open.is_some() && self.own_fresh(id, false) || line.press.is_some() && self.own_fresh(id, true)
    }

    /// The rows on show are of this workspace; `text`: of the text that is on now too.
    fn own_fresh(&self, id: u16, text: bool) -> bool {
        self.own_held(id).is_some_and(|held| {
            held.folder.as_deref() == self.workspace_folder()
                && (!text || held.hash.is_none() || held.hash == self.config_ts.on)
        })
    }

    /// What the row `key` of the section offers now, or with none the section itself.
    pub fn own_offers(&self, id: u16, key: Option<&str>) -> &[Offer] {
        let Some(key) = key else {
            // Its text not run yet, they are those of the one before.
            let own = self.own_section(id).filter(|own| own.built_in || !self.config_ts_pending());
            return own.map_or(&[], |own| &own.section.actions);
        };
        let line = self.own_held(id).and_then(|held| held.lines.iter().find(|line| line.key == key));
        line.filter(|_| self.own_fresh(id, true)).map_or(&[], |line| &line.actions)
    }

    /// Whether the action at `at` of the open section's row `key`, or of its own, asks for a line first.
    pub(super) fn own_types(&self, key: Option<&str>, at: u8) -> bool {
        let Some(Section::Own(id)) = self.sidebar() else { return false };
        let offer = self.own_offers(id, key).get(usize::from(at));
        offer.is_some_and(|offer| offer.input.is_some() && offer.press.is_some())
    }

    /// The menu of the row `key` of the open section, or of its header: what it offers now.
    pub fn own_menu(&self, key: Option<String>) -> Option<MenuOf> {
        let Some(Section::Own(id)) = self.sidebar() else { return None };
        let offers = self.own_offers(id, key.as_deref()).to_vec();
        (!offers.is_empty()).then_some(MenuOf::Own { id, key, offers })
    }

    /// The line being typed for the row `key` of the section, or with none for the section: what its empty field says.
    pub fn own_typing(&self, of: u16, at: Option<&str>) -> Option<&str> {
        match &self.inline_input {
            Some(InlineInput::Own { of: typed, key, offer, .. }) if typed.id == of && key.as_deref() == at => {
                offer.input.as_ref().map(|input| input.hint.as_str())
            }
            _ => None,
        }
    }

    /// What a read now would be of: the open section, else one of Taloplex's own that was never read.
    fn own_of(&self) -> Option<Of> {
        let own = match self.sidebar() {
            Some(Section::Own(id)) => self.own_section(id)?,
            _ => self.own_sections().into_iter().find(|own| own.built_in && self.own_held(own.id).is_none())?,
        };
        // A text that has not said yet what it registers is not asked for rows.
        if !own.built_in && self.config_ts_pending() {
            return None;
        }
        self.own_now(own.id)
    }

    /// The section with the text and the workspace it is of now.
    pub(crate) fn own_now(&self, id: u16) -> Option<Of> {
        let hash = self.config_ts.on.clone().filter(|_| self.own_section(id).is_some_and(|own| !own.built_in));
        self.own_section(id).map(|_| Of { id, hash, folder: self.workspace_folder().map(String::from) })
    }

    /// Whether a section is read now: the open one as it is `opened`, as its text or the workspace changes, as the user
    /// opens a heading whose rows come later, or the `#` names it asked for change, then `READ_EVERY_MS` after the last read ended; one of Taloplex's own once, before it is opened.
    pub fn own_due(&self, opened: bool, now: u64) -> bool {
        self.own_of().is_some_and(|of| match &self.own.asked {
            // What a press does is not read by halves.
            _ if self.own.presses.iter().any(|press| press.id == of.id) => false,
            // Opened again while a read runs: anew, and what that one says is dropped. But not the first read, which it waits for.
            Some(asked) if asked.of == of => {
                (opened && self.own_held(of.id).is_some())
                    || asked.ended.map(|at| now.saturating_sub(at)).is_some_and(|since| {
                        let changed = || asked.names.as_ref().is_some_and(|names| *names != self.names_listed());
                        since >= READ_EVERY_MS || self.own_lacks(asked, since) || since >= AGAIN_MS && changed()
                    })
            }
            _ => true,
        })
    }

    pub(super) fn own_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::SectionRead => {
                let Some(of) = self.own_of() else { return };
                let Some(title) = self.own.titles.get(of.id as usize).cloned() else { return };
                self.own.asks += 1;
                let (ask, hash) = (self.own.asks, of.hash.clone());
                let (unfolded, names) = (self.own_unfolded(of.id), self.names_listed());
                effects.push(Effect::ConfigTsRows { hash, title, ask, unfolded: unfolded.clone() });
                self.own.asked = Some(Asked { of, ask, unfolded, names: Some(names), ended: None });
            }
            // By list mode's ↵ too, which a client may press.
            Step::RowOpen { key, axis } if self.by_user && self.own_open(&key, axis).is_some() => {
                let Some(Section::Own(id)) = self.sidebar() else { return };
                let Some(line) = self.own_held(id).and_then(|held| held.lines.iter().find(|line| line.key == key))
                else {
                    return;
                };
                match (line.press.clone(), line.open.clone()) {
                    (Some(Act { call: Some(call), with, .. }), _) => self.own_call(call, &with, axis, effects),
                    (Some(act), _) => self.own_pressed(id, key, act, effects),
                    (None, Some(open)) => self.own_go(open, axis, effects),
                    _ => {}
                }
            }
            Step::RowAct { key, at, axis } if self.by_user => {
                let Some(Section::Own(id)) = self.sidebar() else { return };
                let Some(offer) = self.own_offers(id, key.as_deref()).get(usize::from(at)).cloned() else { return };
                if self.own_types(key.as_deref(), at) {
                    // The new task's line goes aside for it, as for a project's name.
                    if self.beside_box(&Action::ConfigTs(Step::RowAct { key: key.clone(), at, axis })) == Some(true) {
                        self.put_compose_aside();
                    }
                    return self.own_type(id, key, offer, effects);
                }
                match (offer.press, offer.open) {
                    (Some(Act { call: Some(call), with, .. }), _) => self.own_call(call, &with, axis, effects),
                    (Some(act), _) => self.own_queue(id, key, None, act, None, effects),
                    (None, Some(open)) => self.own_go(open, axis, effects),
                    _ => {}
                }
            }
            Step::Pressed { said } => {
                let Some(press) = self.own.presses.pop_front() else { return };
                if let Err(why) = said {
                    let title = self.own.titles.get(press.id as usize).cloned().unwrap_or_default();
                    let why = truncate(&one_line(&why), TEXT);
                    // Taloplex's own says what to do in its own words.
                    let text = if press.hash.is_some() { format!("{title}: {why}") } else { why };
                    effects.push(Effect::ConfigTsFailed { title: Some(title), text });
                    // As it was; pressed again, that run says, and it too starts from there.
                    let same = |next: &&mut Press| (next.id, &next.key) == (press.id, &press.key) && next.was.is_some();
                    let again = self.own.presses.iter_mut().find(same).filter(|_| press.was.is_some());
                    let held = self.own.held.get_mut(&press.id).filter(|held| held.folder == press.folder);
                    if let Some(next) = again {
                        next.was = press.was;
                    } else if let Some(line) =
                        held.and_then(|held| held.lines.iter_mut().find(|line| Some(&line.key) == press.key.as_ref()))
                        && press.was.is_some()
                    {
                        line.check = press.was;
                    }
                    self.own_untyped(press.typed);
                } else if let (Some(key), Some(_)) = (&press.key, &press.typed) {
                    // What was made in it is seen.
                    let line = self.own_held(press.id).and_then(|held| held.lines.iter().find(|line| line.key == *key));
                    if let Some(fold) = line.filter(|line| line.count.is_some()).map(|line| line.fold.clone()) {
                        self.own.folds.insert((press.id, fold), false);
                    }
                }
                self.own_press(false, effects);
            }
            Step::SectionRows { ask, now, named, said } => {
                if self.own.asked.as_ref().is_none_or(|asked| asked.ask != ask) {
                    return;
                }
                // Closed since, or of another text or workspace by now: the next look asks again.
                let Some(asked) = self.own.asked.take().filter(|asked| self.own_of().as_ref() == Some(&asked.of))
                else {
                    return;
                };
                let empty = self.list_rows().is_empty();
                let held = self.own.held.entry(asked.of.id).or_default();
                // Rows of another workspace are not this one's old ones.
                if held.folder != asked.of.folder {
                    *held = Held { folder: asked.of.folder.clone(), ..Held::default() };
                }
                // Rows that stay as a read fails are of the text before.
                let same = held.hash == asked.of.hash;
                if said.is_ok() || held.lines.is_empty() {
                    held.hash = asked.of.hash.clone();
                }
                match said {
                    Ok(rows) => {
                        let was = std::mem::replace(&mut held.lines, flat(rows));
                        for (at, line) in was.iter().enumerate().filter(|(_, line)| same && line.check == Some(true)) {
                            if self.own.ticked.contains(&(asked.of.id, line.key.clone())) {
                                put_back(&was, &mut held.lines, at);
                            }
                        }
                        held.failed = None;
                    }
                    Err(why) => held.failed = Some(truncate(&one_line(&why), TEXT)),
                }
                let names = asked.names.filter(|_| named);
                self.own.asked = Some(Asked { ended: Some(now), names, ..asked });
                // List mode follows its row (`update`); with none before, it starts past a heading.
                if empty && self.list.is_some() {
                    self.list = Some(self.first_row());
                }
            }
            _ => {}
        }
    }

    /// Whether a press runs or waits: a quit waits for it.
    pub fn own_presses(&self) -> bool {
        !self.own.presses.is_empty()
    }

    /// Whether what runs is a press of the section `title`.
    pub(super) fn own_pressing(&self, title: &str) -> bool {
        self.own
            .presses
            .front()
            .and_then(|press| self.own.titles.get(usize::from(press.id)))
            .is_some_and(|of| of == title)
    }

    /// The user's press on the row `key`: its box is ticked first, then its `act` runs, after those before it.
    fn own_pressed(&mut self, id: u16, key: String, act: Act, effects: &mut Vec<Effect>) {
        let Some(held) = self.own.held.get_mut(&id) else { return };
        let Some(line) = held.lines.iter_mut().find(|line| line.key == key) else { return };
        let was = line.check;
        if let Some(done) = was {
            line.check = Some(!done);
            self.own.ticked.insert((id, key.clone()));
        }
        self.own_queue(id, Some(key), was, act, None, effects);
    }

    /// Runs `act` for the row `key`, or the section, after the presses before it.
    fn own_queue(
        &mut self,
        id: u16,
        key: Option<String>,
        was: Option<bool>,
        act: Act,
        typed: Option<InlineInput>,
        effects: &mut Vec<Effect>,
    ) {
        // The section's own are of the text on now; a row's of the one that gave it, the same (`own_fresh`).
        let Some(Of { hash, folder, .. }) = self.own_now(id) else { return };
        // What a read that runs says is from before.
        self.own.asked.take_if(|asked| asked.of.id == id);
        self.own.presses.push_back(Press { id, hash, folder, key, was, done: was.map(|done| !done), act, typed });
        if self.own.presses.len() == 1 {
            self.own_press(true, effects);
        }
    }

    /// What a press asks of Taloplex itself, at once: it ticks nothing.
    fn own_call(&mut self, call: Call, with: &[serde_json::Value], axis: Axis, effects: &mut Vec<Effect>) {
        // No longer than `with` may be.
        let of = |name: &str| {
            let text = with.first().and_then(|given| given.get(name)?.as_str()).map(str::trim);
            text.filter(|text| !text.is_empty()).map(|text| truncate(text, 4_000))
        };
        match call {
            Call::TasksNew => {
                if !self.task_box(effects) {
                    return;
                }
                if let Some(text) = of("text") {
                    // A line being written waits for the box's next opening.
                    self.put_compose_aside();
                    self.open_box(text, false, effects);
                }
                if let Some(project) = of("project") {
                    self.tag_new_task(&project);
                }
            }
            Call::ExplorerOpen => {
                if let Some(folder) = of("folder") {
                    self.explorer_of(&folder, of("workspace"), of("file"), axis, effects);
                }
            }
        }
    }

    /// Opens what a row or an action names, as a project's link (`project_link`).
    fn own_go(&mut self, open: String, axis: Axis, effects: &mut Vec<Effect>) {
        match open.strip_suffix('/') {
            _ if web(&open) => self.link_open(open, None, false, axis, effects),
            Some(path) if self.repo_listed(path) => self.act(Action::RepoClick { path: path.into(), axis }, effects),
            Some(path) => {
                let path = if path.is_empty() { "/" } else { path };
                self.open_terminal_at(axis, Some(path.into()), effects);
            }
            None => self.open_listed(open, axis, effects),
        }
    }

    /// The line `offer` asks for is typed in the list: for the row `key` in its place, for a heading or the section over the rows.
    fn own_type(&mut self, id: u16, key: Option<String>, offer: Offer, effects: &mut Vec<Effect>) {
        self.name_over_talk(effects);
        if self.inline_may_start()
            && let Some(of) = self.own_now(id)
        {
            let text = Field::new(offer.input.as_ref().map_or("", |input| &input.text), TYPED);
            self.inline_input = Some(InlineInput::Own { of, key, offer, text, left: vec![] });
        }
    }

    /// ↵ on it: its action runs with the line. An empty one ends the typing.
    pub(crate) fn own_typed(&mut self, effects: &mut Vec<Effect>) {
        let Some(InlineInput::Own { of, key, offer, text, mut left }) = self.inline_input.take() else { return };
        let line = one_line(text.text()).trim().to_string();
        let id = of.id;
        let field = |line: &str, left| InlineInput::Own {
            of: of.clone(),
            key: key.clone(),
            offer: offer.clone(),
            text: Field::new(line, TYPED),
            left,
        };
        let from = field(&line, vec![]);
        // One that failed meanwhile is next, else an empty one.
        let next = if left.is_empty() { None } else { Some(left.remove(0)) };
        let asks = !line.is_empty() && offer.input.as_ref().is_some_and(|input| input.again);
        let again = next.is_some() || asks;
        self.inline_input = again.then(|| field(&next.unwrap_or_default(), left));
        let Some(mut act) = offer.press.clone().filter(|_| !line.is_empty()) else { return };
        act.with.push(line.into());
        self.own_queue(id, key, None, act, Some(from), effects);
    }

    /// The run of a typed line failed: the line is there to change; where another is typed for the same by now, after that one.
    fn own_untyped(&mut self, typed: Option<InlineInput>) {
        let Some(InlineInput::Own { of: was, key: at, offer: for_, text: line, .. }) = &typed else { return };
        let free = matches!(self.mode(), super::Mode::Normal | super::Mode::List);
        match &mut self.inline_input {
            Some(InlineInput::Own { of, key, offer, text, left }) if (&*of, &*key, &*offer) == (was, at, for_) => {
                left.push(line.text().to_string());
                if text.text().is_empty() {
                    *text = Field::new(&left.remove(0), TYPED);
                }
                return;
            }
            Some(InlineInput::Own { text, .. }) if !text.text().is_empty() => return,
            None if !free => return,
            None | Some(InlineInput::Own { .. }) => {}
            Some(_) => return,
        }
        self.inline_input = typed;
        self.own_settle_typing();
    }

    /// The line typed for a row that went, in a section that closed, or of another text or workspace, ends.
    fn own_settle_typing(&mut self) {
        let Some(InlineInput::Own { of, key, .. }) = &self.inline_input else { return };
        let there = key.as_ref().is_none_or(|key| self.own_lines(of.id).iter().any(|line| line.key == *key));
        if self.sidebar() != Some(Section::Own(of.id)) || self.own_now(of.id).as_ref() != Some(of) || !there {
            self.inline_input = None;
        }
    }

    /// Runs the first press that waits; `first`: none ran before it.
    fn own_press(&self, first: bool, effects: &mut Vec<Effect>) {
        let Some(Press { id, hash, folder, done, act, .. }) = self.own.presses.front() else { return };
        let title = self.own.titles.get(*id as usize).cloned().unwrap_or_default();
        let mut with = act.with.clone();
        with.extend(done.map(serde_json::Value::from));
        let (hash, folder) = (hash.clone(), folder.clone());
        effects.push(Effect::ConfigTsPress { hash, title, run: act.run.clone(), with, folder, first });
    }

    /// The boxes ticked while a section was open do not stay once it is closed.
    pub(crate) fn own_closed(&mut self) {
        let open = self.sidebar();
        self.own.ticked.retain(|(id, _)| open == Some(Section::Own(*id)));
        self.own_settle_typing();
    }

    /// After what is registered changed: numbers for new titles, and what is no longer there goes.
    pub(super) fn own_settle(&mut self) {
        let all = self.config_ts_sections().iter().chain(self.config_ts_sections_built_in());
        let new: Vec<String> = all.map(|own| own.title.clone()).collect();
        number(&mut self.own.titles, new);
        let live: Vec<u16> = self.own_sections().iter().map(|own| own.id).collect();
        let whose: Vec<(u16, bool)> = self.own_sections().iter().map(|own| (own.id, own.built_in)).collect();
        self.own.held.retain(|id, held| whose.contains(&(*id, held.hash.is_none())));
        self.own.asked.take_if(|asked| !live.contains(&asked.of.id));
        for id in (0..self.own.titles.len() as u16).filter(|id| !live.contains(id)) {
            self.section_gone(Section::Own(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;
    use crate::model::config_ts::{Own, Registered};
    use crate::model::{Kind, Origin};

    fn own(title: &str) -> OwnSection {
        OwnSection { title: title.into(), icon: Icon::Book, empty: String::new(), actions: vec![] }
    }

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    /// `config.ts` on, with these sections.
    fn on(m: &mut Model, hash: &str, titles: &[&str]) {
        step(
            m,
            Step::Read {
                file: Some(hash.into()),
                on: Some(hash.into()),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        );
        let sections = titles.iter().map(|title| own(title)).collect();
        let said = Ok(Registered { commands: vec![], sections, ..Registered::default() });
        step(m, Step::Ran { hash: hash.into(), said, taken: vec![] });
    }

    fn open(m: &mut Model, id: u16) {
        m.update(Action::ToggleSection { section: Section::Own(id) }.sent_by(Origin::User));
    }

    fn rows(json: &str) -> Vec<Row> {
        serde_json::from_str(json).unwrap()
    }

    fn answer(m: &mut Model, ask: u64, now: u64, said: Result<&str, &str>) {
        step(m, Step::SectionRows { ask, now, named: true, said: said.map(rows).map_err(String::from) });
    }

    const SKILLS: &str = r#"[{"title": "flow", "rows": [{"title": "Claude", "rows": [
        {"title": "tidy", "open": "/s/tidy/SKILL.md", "hover": "Tidies\n/s", "icon": "link", "tone": "dim"},
        {"title": "tidy", "open": "relative"}]}]}, {"title": "Global", "rows": []}]"#;

    #[test]
    fn a_section_is_there_while_its_file_is_on_and_the_users_takes_a_built_in_ones_place() {
        let mut m = Model::default();
        step(
            &mut m,
            Step::BuiltIn {
                said: Ok(Registered { commands: vec![], sections: vec![own("Skills")], ..Registered::default() }),
            },
        );
        on(&mut m, "a", &["Mine", "Skills"]);
        let all = |m: &Model| m.own_sections().iter().map(|own| (own.section.title.clone(), own.built_in)).collect();
        let now: Vec<(String, bool)> = all(&m);
        assert_eq!(now, [("Skills".to_string(), false), ("Mine".to_string(), false)]);
        let mine = m.own_sections()[1].id;
        open(&mut m, mine);
        assert_eq!((m.sidebar(), m.section_title(Section::Own(mine))), (Some(Section::Own(mine)), "Mine"));
        // Another text without it: it closes. The built-in one is Taloplex's again.
        on(&mut m, "b", &[]);
        step(
            &mut m,
            Step::Read {
                file: Some("b".into()),
                on: Some("b".into()),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        );
        let now: Vec<(String, bool)> = all(&m);
        assert_eq!((m.sidebar(), now), (None, vec![("Skills".to_string(), true)]));
        open(&mut m, mine);
        assert_eq!(m.sidebar(), None, "none that is gone opens");
    }

    #[test]
    fn it_is_read_as_it_opens_then_after_a_while_and_never_closed() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        assert!(!m.own_due(false, 0) && step(&mut m, Step::SectionRead).is_empty(), "closed");
        open(&mut m, 0);
        assert!(m.own_due(true, 0));
        let read = |ask, unfolded: &[&str]| {
            let unfolded = unfolded.iter().map(|key| key.to_string()).collect();
            [Effect::ConfigTsRows { hash: Some("a".into()), title: "Mine".into(), ask, unfolded }]
        };
        assert_eq!(step(&mut m, Step::SectionRead), read(1, &[]));
        assert!(!m.own_due(true, 60_000), "its first read is waited for");
        answer(&mut m, 1, 1_000, Ok(SKILLS));
        assert!(!m.own_due(false, 1_000 + READ_EVERY_MS - 1) && m.own_due(false, 1_000 + READ_EVERY_MS));
        assert!(m.own_due(true, 1_001), "opened again");
        // Another text: at once, and what the one before still says is dropped.
        assert_eq!(step(&mut m, Step::SectionRead), read(2, &["Claude", "Global", "flow"]));
        assert!(!m.own_due(false, 60_000) && m.own_due(true, 60_000), "it still runs; opened again, anew");
        step(
            &mut m,
            Step::Read {
                file: Some("b".into()),
                on: Some("a".into()),
                reloads: true,
                saved: true,
                items: Default::default(),
            },
        );
        let said = Ok(Registered { commands: vec![], sections: vec![own("Mine")], ..Registered::default() });
        step(&mut m, Step::Tried { hash: "b".into(), said, taken: vec![] });
        assert!(m.sidebar() == Some(Section::Own(0)) && m.own_due(false, 1_001), "a reload keeps it open");
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 1_002, Ok("[]"));
        assert_eq!(m.own_lines(0).len(), 5);
        // A failure keeps the rows, and says why.
        answer(&mut m, 3, 1_003, Err("line 2:\nno"));
        assert_eq!((m.own_lines(0).len(), m.own_read(0)), (5, (Some("line 2: no"), true)));
    }

    #[test]
    fn rows_are_list_rows_that_fold_and_open_their_file() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        m.list = Some(0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok(SKILLS));
        let levels: Vec<_> = m.own_lines(0).iter().map(|line| (line.depth, line.count)).collect();
        assert_eq!(levels, [(0, Some(2)), (1, Some(2)), (2, None), (2, None), (0, Some(0))]);
        assert_eq!((m.list_rows().len(), m.list), (5, Some(2)), "past both headings");
        // A read that puts a row above it: still on its own.
        let more = SKILLS.replacen(r#"{"title": "tidy""#, r#"{"title": "a"}, {"title": "tidy""#, 1);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 0, Ok(&more));
        assert_eq!(m.list, Some(3));
        m.update(Action::ListChoose { axis: Axis::Right }.sent_by(Origin::Socket));
        assert!(!m.panes.iter().any(|pane| matches!(pane.kind, Kind::File { .. })), "its path is the user's");
        m.update(Action::ListChoose { axis: Axis::Right }.sent_by(Origin::User));
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::File { path: "/s/tidy/SKILL.md".into() }));
        // The second of one title is its own row, and a path that is not full opens nothing.
        let keys: Vec<String> = m.own_lines(0).iter().map(|line| line.key.clone()).collect();
        assert!(keys[3] != keys[4] && m.own_open(&keys[4], Axis::Right).is_none(), "{keys:?}");
        m.update(Action::GroupFold { group: ListGroup::Own(0, keys[0].clone()) }.sent_by(Origin::User));
        assert_eq!(m.own_lines(0).len(), 2);
        // Another of its title, by a key of its own: not folded too.
        open(&mut m, 0);
        let other = SKILLS.replacen(r#"{"title": "flow""#, r#"{"title": "flow", "key": "/b/flow""#, 1);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 3, 0, Ok(&other));
        assert_eq!(m.own_lines(0).len(), 5);
    }

    #[test]
    fn a_heading_in_a_heading_folds_alone_and_one_that_starts_folded_opens() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        let copies = r#"{"title": "copies", "detail": "differs", "folded": true, "runners": ["codex", "nobody", "claude"],
            "rows": [{"title": "one"}, {"title": "two"}]}"#;
        // Ten deep.
        let deep = format!("{}{}", r#"{"title": "deep", "rows": ["#.repeat(10), "]}".repeat(10));
        let all = format!(
            r#"[{{"title": "Global", "rows": [{{"title": "All", "rows": [{{"title": "a"}}, {copies}]}}, {deep}]}}]"#
        );
        answer(&mut m, 1, 0, Ok(&all));
        let titles = |m: &Model| m.own_lines(0).iter().map(|line| line.title.clone()).collect::<Vec<_>>();
        let deep = titles(&m).split_off(4);
        assert_eq!(
            (titles(&m)[..4].join(" "), deep.len()),
            ("Global All a copies".into(), 7),
            "a ninth level is left out"
        );
        let titles = |m: &Model| titles(m).into_iter().filter(|title| title != "deep").collect::<Vec<_>>();
        let line = |m: &Model, at: usize| m.own_lines(0)[at].clone();
        assert_eq!((line(&m, 0).count, line(&m, 1).count), (Some(2), Some(2)), "one with a detail is one");
        assert_eq!(line(&m, 3).runners, [RunnerId::Claude, RunnerId::Codex]);
        let fold = |m: &mut Model, at: usize| {
            let group = ListGroup::Own(0, line(m, at).key);
            m.update(Action::GroupFold { group }.sent_by(Origin::User));
        };
        fold(&mut m, 3);
        assert_eq!(titles(&m), ["Global", "All", "a", "copies", "one", "two"]);
        // Its own fold is kept under another's.
        fold(&mut m, 1);
        assert_eq!(titles(&m), ["Global", "All"]);
        fold(&mut m, 1);
        assert_eq!(titles(&m).len(), 6);
        // Read again with the other default: what the user opened stays open.
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 0, Ok(&all.replace("\"folded\": true", "\"folded\": false")));
        assert_eq!(titles(&m).len(), 6);
        fold(&mut m, 3);
        assert_eq!(titles(&m), ["Global", "All", "a", "copies"]);
    }

    #[test]
    fn a_heading_whose_rows_come_later_is_read_as_it_opens_and_keeps_its_fold_by_its_key() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        let closed =
            r#"{"title": "Atlas", "key": "/n/atlas", "icon": "folder", "folded": true, "rows": [], "later": true}"#;
        let quiet = format!(r#"[{{"title": "Quiet", "rows": [{closed}, {{"title": "b"}}]}}]"#);
        answer(&mut m, 1, 0, Ok(&quiet));
        let atlas = m.own_lines(0)[1].clone();
        assert_eq!((m.own_lines(0)[0].count, atlas.entry, atlas.counted), (Some(2), true, false));
        assert!(!m.own_due(false, 1));
        m.update(Action::GroupFold { group: ListGroup::Own(0, atlas.key) }.sent_by(Origin::User));
        assert!(m.own_due(false, 1), "at once");
        let told = |effects: Vec<Effect>| match &effects[..] {
            [Effect::ConfigTsRows { unfolded, .. }] => unfolded.join(" "),
            _ => panic!("{effects:?}"),
        };
        assert_eq!(told(step(&mut m, Step::SectionRead)), "/n/atlas Quiet");
        // It still says later: not asked again and again.
        answer(&mut m, 2, 1, Ok(&quiet));
        assert!(!m.own_due(false, 2));
        // One that comes open is waited for a little: its name may be another each time.
        let named = |at: u32| format!(r#"[{{"title": "{at}", "rows": [], "later": true}}]"#);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 3, 2, Ok(&named(1)));
        assert!(!m.own_due(false, 2) && m.own_due(false, 2 + AGAIN_MS));
        // Under another heading by now, and open there.
        let open = closed.replace(r#""rows": [], "later": true"#, r#""rows": [{"title": "README.md"}]"#);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 4, 2, Ok(&format!(r#"[{{"title": "Active", "rows": [{open}]}}]"#)));
        let titles: Vec<_> = m.own_lines(0).iter().map(|line| line.title.as_str()).collect();
        assert_eq!(titles, ["Active", "Atlas", "README.md"]);
    }

    #[test]
    fn a_row_has_a_box_facts_and_an_icon_or_is_a_task_which_a_change_reads_again() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        let id = m.tasks.add("Retry".into(), 2, crate::tasks::State::Running);
        step(&mut m, Step::SectionRead);
        let all = format!(
            r#"[{{"title": "To do", "count": 7, "rows": [{{"title": "a", "check": true}}]}},
            {{"title": "b", "icon": {{"emoji": "🛰️"}}, "facts": [{{"icon": "pin"}}, {{"text": "3d\nlate", "tone": "error"}}]}},
            {{"title": "c", "icon": {{"file": "c.md"}}}}, {{"task": {id}}}, {{"task": 999}}]"#
        );
        answer(&mut m, 1, 0, Ok(&all));
        let lines = m.own_lines(0);
        assert_eq!((lines.len(), lines[0].count, lines[1].check), (5, Some(7), Some(true)), "none of a task not there");
        assert_eq!((lines[2].facts[1].text.as_str(), &lines[2].icon), ("3d late", &Some(RowIcon::Emoji("🛰️".into()))));
        assert_eq!(m.own_list_rows(0)[4], ListRow::Task(id));
        m.tasks.set_state(id, crate::tasks::State::Done);
        assert_eq!(m.own_lines(0).len(), 4, "nor of one done");
        m.tasks.set_state(id, crate::tasks::State::Running);
        // Its project now: what `projects.list` gave is old, a second after the read at the soonest.
        m.tasks.get_mut(id).unwrap().project = Some("atlas".into());
        assert!(!m.own_due(false, AGAIN_MS - 1) && m.own_due(false, AGAIN_MS));
        // Not one that did not ask.
        step(&mut m, Step::SectionRead);
        step(&mut m, Step::SectionRows { ask: 2, now: 0, named: false, said: Ok(vec![]) });
        m.tasks.get_mut(id).unwrap().project = None;
        assert!(!m.own_due(false, AGAIN_MS));
    }

    #[test]
    fn a_press_ticks_at_once_runs_one_at_a_time_and_stays_until_the_section_closes() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        let todo = |title: &str| {
            format!(r#"{{"title": "{title}", "check": false, "press": {{"run": "tick", "with": ["{title}"]}}}}"#)
        };
        let all = |todos: &[&str], later: &[&str]| {
            let rows = |titles: &[&str]| titles.iter().map(|title| todo(title)).collect::<Vec<_>>().join(",");
            let later = (!later.is_empty()).then(|| format!(r#"{{"title": "Later", "rows": [{}]}}"#, rows(later)));
            let rows =
                [Some(rows(todos)).filter(|rows| !rows.is_empty()), later].into_iter().flatten().collect::<Vec<_>>();
            format!(r#"[{{"title": "To do", "rows": [{}]}}]"#, rows.join(","))
        };
        answer(&mut m, 1, 0, Ok(&all(&["a", "b", "c"], &["d"])));
        let m0 = m.workspace_folder().map(String::from);
        let key = |m: &Model, title: &str| m.own_lines(0).iter().find(|line| line.title == title).unwrap().key.clone();
        let press = |m: &mut Model, title: &str, origin| {
            let act = m.own_open(&key(m, title), Axis::Right).unwrap();
            m.update(act.sent_by(origin))
        };
        let runs = |title: &str, done: bool, first: bool| {
            let (hash, with) = (Some("a".into()), vec![title.into(), done.into()]);
            let (title, run, folder) = ("Mine".into(), "tick".into(), m0.clone());
            [Effect::ConfigTsPress { hash, title, run, with, folder, first }]
        };
        let shown = |m: &Model| {
            let said = |line: &&Line| format!("{}{}", line.title, if line.check == Some(true) { "+" } else { "" });
            m.own_lines(0).iter().map(said).collect::<Vec<_>>().join(" ")
        };
        press(&mut m, "b", Origin::Socket);
        assert_eq!(shown(&m), "To do a b c Later d", "a client's");
        // A read that runs as it is pressed is from before: dropped.
        step(&mut m, Step::SectionRead);
        assert_eq!(press(&mut m, "b", Origin::User), runs("b", true, true));
        answer(&mut m, 2, 1, Ok(&all(&["a", "b", "c"], &["d"])));
        assert_eq!(press(&mut m, "d", Origin::User), [], "it waits");
        assert_eq!((shown(&m).as_str(), m.own_due(false, 60_000)), ("To do a b+ c Later d+", false));
        assert_eq!(step(&mut m, Step::Pressed { said: Ok(()) }), runs("d", true, false));
        assert_eq!(step(&mut m, Step::Pressed { said: Ok(()) }), []);
        assert!(m.own_due(false, 2), "read at once");
        // The file gives neither: both stay where they were, one's heading too, and untick.
        step(&mut m, Step::SectionRead);
        answer(&mut m, 3, 2, Ok(&all(&["a", "c"], &[])));
        assert_eq!(shown(&m), "To do a b+ c Later d+");
        assert_eq!((m.own_lines(0)[0].count, m.own_lines(0)[4].count), (Some(2), Some(0)), "the open ones");
        assert_eq!(press(&mut m, "b", Origin::User), runs("b", false, true));
        // One that fails is as it was, and says why.
        let said = step(&mut m, Step::Pressed { said: Err("it changed\nmeanwhile".into()) });
        let text = "Mine: it changed meanwhile".to_string();
        assert_eq!(said, [Effect::ConfigTsFailed { title: Some("Mine".into()), text }]);
        assert_eq!(shown(&m), "To do a b+ c Later d+");
        // So are two in a row that both fail: as before the first.
        press(&mut m, "a", Origin::User);
        press(&mut m, "a", Origin::User);
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        assert_eq!(shown(&m), "To do a b+ c Later d+");
        open(&mut m, 0);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 4, 3, Ok(&all(&["a", "c"], &[])));
        assert_eq!(shown(&m), "To do a c");
        // Rows of a text before press nothing: the next may mean another by `tick`.
        let a = key(&m, "a");
        on(&mut m, "b", &["Mine"]);
        assert_eq!((shown(&m).as_str(), m.own_open(&a, Axis::Right)), ("To do a c", None));
        step(&mut m, Step::SectionRead);
        answer(&mut m, 5, 4, Err("no"));
        assert_eq!((shown(&m).as_str(), m.own_open(&a, Axis::Right)), ("To do a c", None), "nor once a read failed");
        step(&mut m, Step::SectionRead);
        answer(&mut m, 6, 5, Ok(&all(&["a", "c"], &[])));
        assert!(m.own_open(&a, Axis::Right).is_some());
    }

    #[test]
    fn a_row_opens_a_page_or_a_folder_too() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        let read = |m: &mut Model, ask| {
            open(m, 0);
            step(m, Step::SectionRead);
            answer(
                m,
                ask,
                0,
                Ok(r#"[{"title": "page", "open": "https://example.com/a"}, {"title": "folder", "open": "/s/app/"},
                    {"title": "no", "open": "javascript:alert(1)"}]"#),
            );
        };
        let click = |m: &mut Model, title: &str| {
            let key = m.own_lines(0).iter().find(|line| line.title == title).unwrap().key.clone();
            let act = m.own_open(&key, Axis::Right);
            act.map(|act| m.update(act.sent_by(Origin::User))).is_some()
        };
        read(&mut m, 1);
        assert!(!click(&mut m, "no") && click(&mut m, "page"));
        assert!(m.panes.iter().any(|p| matches!(&p.kind, Kind::Web { url, .. } if url == "https://example.com/a")));
        if m.sidebar().is_some() {
            open(&mut m, 0);
        }
        read(&mut m, 2);
        assert!(click(&mut m, "folder"));
        assert!(m.panes.iter().any(|p| p.kind == Kind::Terminal), "{:?}", m.panes);
    }

    #[test]
    fn the_one_being_tried_is_there_with_the_flag_alone() {
        let mut m = Model::default();
        let sections = vec![own("Skills"), own(TRIED)];
        step(&mut m, Step::BuiltIn { said: Ok(Registered { sections, ..Registered::default() }) });
        assert_eq!(m.own_sections().len(), 2);
        let features = Features::all().only(|feature| feature != Feature::ConfigTs);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(m.own_sections().len(), 1);
    }

    #[test]
    fn a_text_put_back_keeps_its_section_open_and_is_read_once_it_answers() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok(SKILLS));
        // As Undo on the reload card leaves it: another text on, which has not said what it registers.
        step(
            &mut m,
            Step::Read {
                file: Some("b".into()),
                on: Some("b".into()),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        );
        assert_eq!((m.sidebar(), m.own_lines(0).len()), (Some(Section::Own(0)), 5));
        assert!(!m.own_due(true, 60_000), "nothing to ask yet");
        let said = Ok(Registered { commands: vec![], sections: vec![own("Mine")], ..Registered::default() });
        step(&mut m, Step::Ran { hash: "b".into(), said, taken: vec![] });
        assert!(m.own_due(false, 0));
        // One without it closes it.
        on(&mut m, "c", &[]);
        assert_eq!(m.sidebar(), None);
    }

    #[test]
    fn a_read_of_a_section_closed_or_gone_since_is_dropped_and_asked_again() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        open(&mut m, 0);
        answer(&mut m, 1, 0, Ok(SKILLS));
        open(&mut m, 0);
        assert!(m.own_lines(0).is_empty() && m.own_due(false, 0));
        // The flag goes off as it is read: its answer never comes.
        step(&mut m, Step::SectionRead);
        let features = |m: &mut Model, on: &[Feature]| {
            m.update(
                Action::SetFeatures { features: Features::all().only(|feature| on.contains(&feature)) }
                    .sent_by(Origin::System),
            )
        };
        features(&mut m, &[]);
        assert_eq!(m.sidebar(), None);
        // The flag is of the user's own file: Taloplex's section is there, and read, with it off.
        step(
            &mut m,
            Step::BuiltIn {
                said: Ok(Registered { commands: vec![], sections: vec![own("Skills")], ..Registered::default() }),
            },
        );
        assert!(m.own_due(false, 0));
        let id = m.own_sections()[0].id;
        assert!(matches!(&step(&mut m, Step::SectionRead)[..], [Effect::ConfigTsRows { hash: None, .. }]));
        answer(&mut m, 3, 0, Ok(SKILLS));
        assert_eq!((m.sections().contains(&Section::Own(id)), m.own_lines(id).len()), (true, 5));
        features(&mut m, &[Feature::ConfigTs]);
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        assert!(m.own_due(false, 0), "not stuck on the read that was dropped");
    }

    #[test]
    fn taloplexs_own_is_read_once_before_it_opens() {
        let mut m = Model::default();
        step(
            &mut m,
            Step::BuiltIn {
                said: Ok(Registered { commands: vec![], sections: vec![own("Skills")], ..Registered::default() }),
            },
        );
        assert!(m.own_due(false, 0));
        step(&mut m, Step::SectionRead);
        open(&mut m, 0);
        assert!(!m.own_due(true, 0), "opened as its first read runs: waited for");
        open(&mut m, 0);
        answer(&mut m, 1, 0, Ok(SKILLS));
        assert!(!m.own_due(false, 60_000), "closed, it is not read again");
        open(&mut m, 0);
        assert!(m.own_lines(0).len() == 5 && m.own_due(true, 1), "there at once, then read anew");
    }

    #[test]
    fn one_of_the_users_in_the_place_of_a_built_in_has_none_of_its_rows_nor_the_other_way_round() {
        let mut m = Model::default();
        step(
            &mut m,
            Step::BuiltIn {
                said: Ok(Registered { commands: vec![], sections: vec![own("Skills")], ..Registered::default() }),
            },
        );
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok(SKILLS));
        on(&mut m, "a", &["Skills"]);
        assert_eq!((m.own_lines(0).len(), m.own_read(0)), (0, (None, false)));
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 0, Ok(SKILLS));
        assert_eq!(m.own_lines(0).len(), 5);
        open(&mut m, 0);
        on(&mut m, "b", &[]);
        assert!(m.own_lines(0).is_empty() && m.own_due(false, 0), "Taloplex's own again: read");
    }

    #[test]
    fn rows_of_another_workspace_open_nothing_and_go_if_this_ones_cannot_be_read() {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok(SKILLS));
        let tidy = m.own_lines(0)[2].key.clone();
        assert!(m.own_open(&tidy, Axis::Right).is_some());
        m.own.held.get_mut(&0).unwrap().folder = Some("/another".into());
        assert!(m.own_lines(0).len() == 5 && m.own_open(&tidy, Axis::Right).is_none());
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 0, Err("no"));
        assert_eq!((m.own_lines(0).len(), m.own_read(0)), (0, (Some("no"), true)));
    }

    #[test]
    fn a_command_opens_a_file_only_while_it_runs_and_nothing_is_in_the_way() {
        let mut m = Model::default();
        let asks = |title: &str| Step::Open { title: title.into(), path: "/s/a.md".into() };
        assert_eq!(step(&mut m, asks("One")), []);
        assert!(m.panes.is_empty());
        let commands = vec![Own { title: "One".into(), key: None }];
        step(&mut m, Step::BuiltIn { said: Ok(Registered { commands, sections: vec![], ..Registered::default() }) });
        m.update(Action::ConfigTs(Step::Key { title: "One".into(), built_in: true }).sent_by(Origin::User));
        m.keys = true;
        let told = step(&mut m, asks("One"));
        assert_eq!(told, [Effect::Notice { text: "No file opened: the key reference is open".into() }]);
        m.keys = false;
        step(&mut m, asks("One"));
        assert!(m.panes.iter().any(|pane| pane.kind == Kind::File { path: "/s/a.md".into() }));
    }

    fn user(m: &mut Model, action: Action) -> Vec<Effect> {
        m.update(action.sent_by(Origin::User))
    }

    /// The press of the action at `at` of the row `title`, or of the section.
    fn act(m: &Model, title: Option<&str>, at: u8) -> Action {
        let of = |title: &str| m.own_lines(0).iter().find(|line| line.title == title).unwrap().key.clone();
        Action::ConfigTs(Step::RowAct { key: title.map(of), at, axis: Axis::Right })
    }

    fn type_in(m: &mut Model, text: &str) {
        user(m, Action::FieldEdit { edit: crate::edit::Edit::Insert(text.into()) });
    }

    /// What it pressed: its `run` and what it is given, as JSON.
    fn ran(effects: &[Effect]) -> String {
        let said = effects.iter().filter_map(|effect| match effect {
            Effect::ConfigTsPress { run, with, .. } => Some(format!("{run}{}", serde_json::json!(with))),
            _ => None,
        });
        said.collect::<Vec<_>>().join(" ")
    }

    const ACTIONS: &str = r#"[{"title": "To do", "actions": [
            {"title": "New to-do", "icon": "plus", "press": {"run": "add", "with": ["n"]}, "input": {"hint": "To do", "again": true}},
            {"title": "Open its note", "icon": "file", "open": "/n/todo.md"}, {"title": "does nothing"}],
        "rows": [{"title": "call", "check": false, "press": {"run": "tick"}, "actions": [
            {"title": "Start a task…", "press": {"call": "tasks.new", "with": [{"text": "call", "project": "atlas"}]}},
            {"title": "Edit…", "press": {"run": "edit"}, "input": {"hint": "To do", "text": "call"}},
            {"title": "Forget", "press": {"run": "forget"}}]}]},
        {"title": "Atlas", "folded": true, "icon": "folder", "rows": [{"title": "a.md"}], "actions": [
            {"title": "New note…", "press": {"run": "note"}, "input": {"hint": "Note"}}]}]"#;

    fn with_actions() -> Model {
        let mut m = Model::default();
        on(&mut m, "a", &["Mine"]);
        open(&mut m, 0);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok(ACTIONS));
        m
    }

    #[test]
    fn a_row_and_a_heading_offer_what_the_file_gives_in_one_menu() {
        let mut m = with_actions();
        let titles = |m: &Model, key: Option<&str>| {
            m.own_offers(0, key).iter().map(|offer| offer.title.clone()).collect::<Vec<_>>().join(", ")
        };
        let (head, call) = (m.own_lines(0)[0].key.clone(), m.own_lines(0)[1].key.clone());
        assert_eq!(titles(&m, Some(&head)), "New to-do, Open its note", "one that does nothing is left out");
        let menu = |m: &Model, key: &str| {
            let row = m.own_menu(Some(key.into())).unwrap();
            Action::RowMenu { row, dots: None, keys: true }
        };
        assert!(m.refusal(&menu(&m, &call), Origin::Socket).is_some(), "the user's alone");
        let shown = menu(&m, &call);
        user(&mut m, shown);
        let labels =
            |m: &Model| m.row_menu().map(|(_, items)| items.iter().map(|i| m.menu_label(*i)).collect::<Vec<_>>());
        assert_eq!(labels(&m).unwrap(), ["Start a task…", "Edit…", "Forget"]);
        let pick = |at| Action::RowMenuChoose { index: Some(at) };
        assert!(m.refusal(&pick(2), Origin::Socket).is_some());
        assert_eq!(ran(&user(&mut m, pick(2))), "forget[]");
        assert_eq!((m.own_lines(0)[1].check, m.row_menu().is_none()), (Some(false), true), "no tick");
        // A read that gives other ones closes the menu: its places are others'.
        step(&mut m, Step::Pressed { said: Ok(()) });
        let shown = menu(&m, &call);
        user(&mut m, shown);
        step(&mut m, Step::SectionRead);
        answer(&mut m, 2, 9, Ok(ACTIONS));
        assert!(m.row_menu().is_some(), "the same");
        step(&mut m, Step::SectionRead);
        answer(&mut m, 3, 9, Ok(&ACTIONS.replace("Forget", "Delete")));
        assert!(m.row_menu().is_none());
        // One that opens, opens.
        let note = act(&m, Some("To do"), 1);
        let panes = m.panes.len();
        user(&mut m, note.clone());
        assert_eq!(m.panes.len(), panes + 1);
        assert!(m.update(note.sent_by(Origin::Socket)).is_empty());
        // Rows of a text before offer nothing.
        m.config_ts.on = Some("b".into());
        assert_eq!(titles(&m, Some(&head)), "");
    }

    #[test]
    fn a_line_is_typed_for_an_action_and_comes_back_if_it_fails() {
        let mut m = with_actions();
        let typed = |m: &Model| m.inline_input.as_ref().map(|input| input.text().text().to_string());
        let new = act(&m, Some("To do"), 0);
        user(&mut m, new.clone());
        let head = m.own_lines(0)[0].key.clone();
        assert_eq!((m.own_typing(0, Some(&head)), m.own_typing(0, None)), (Some("To do"), None));
        assert!(m.refusal(&Action::InlineSubmit, Origin::Socket).is_some());
        assert!(!serde_json::to_string(&m.inline_input).unwrap().contains("To do"));
        assert!(m.field_hidden(), "never in the state");
        type_in(&mut m, " milk ");
        assert_eq!(ran(&user(&mut m, Action::InlineSubmit)), r#"add["n","milk"]"#);
        assert_eq!(typed(&m).as_deref(), Some(""), "the next one");
        // It failed: the words are there again. Not over what is typed since.
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        assert_eq!(typed(&m).as_deref(), Some("milk"));
        user(&mut m, Action::InlineSubmit);
        type_in(&mut m, "eggs");
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        assert_eq!(typed(&m).as_deref(), Some("eggs"));
        user(&mut m, Action::InlineSubmit);
        assert_eq!(typed(&m).as_deref(), Some("milk"), "the one that failed is next");
        // Both fail as a third is typed: cleared, that one gives way to them, in their order.
        user(&mut m, Action::InlineSubmit);
        type_in(&mut m, "x");
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        user(&mut m, Action::FieldEdit { edit: crate::edit::Edit::SelectAll });
        user(&mut m, Action::FieldEdit { edit: crate::edit::Edit::Insert(String::new()) });
        step(&mut m, Step::Pressed { said: Err("no".into()) });
        for line in ["eggs", "milk"] {
            assert_eq!(typed(&m).as_deref(), Some(line));
            user(&mut m, Action::InlineSubmit);
        }
        step(&mut m, Step::Pressed { said: Ok(()) });
        step(&mut m, Step::Pressed { said: Ok(()) });
        assert!(user(&mut m, Action::InlineSubmit).is_empty() && m.inline_input.is_none(), "an empty one ends it");
        // One that is not `again` ends; a folded row opens once what was made in it is there.
        let edit = act(&m, Some("call"), 1);
        user(&mut m, edit);
        assert_eq!(typed(&m).as_deref(), Some("call"));
        assert_eq!(ran(&user(&mut m, Action::InlineSubmit)), r#"edit["call"]"#);
        assert!(m.inline_input.is_none());
        step(&mut m, Step::Pressed { said: Ok(()) });
        let note = act(&m, Some("Atlas"), 0);
        user(&mut m, note);
        type_in(&mut m, "Plan");
        user(&mut m, Action::InlineSubmit);
        assert_eq!(m.own_lines(0).len(), 3);
        step(&mut m, Step::Pressed { said: Ok(()) });
        assert_eq!(m.own_lines(0).len(), 4, "open");
        // The text that gave it is another by now: ↵ would run what was not offered.
        user(&mut m, new.clone());
        m.config_ts.on = Some("b".into());
        user(&mut m, Action::FieldEdit { edit: crate::edit::Edit::Insert("x".into()) });
        assert!(m.inline_input.is_none());
        m.config_ts.on = Some("a".into());
        // The section closes, or the row goes: the typing ends.
        user(&mut m, new.clone());
        open(&mut m, 0);
        assert!(m.inline_input.is_none());
        open(&mut m, 0);
        user(&mut m, new);
        assert!(m.inline_input.is_some());
        m.own.asked = None;
        step(&mut m, Step::SectionRead);
        let ask = m.own.asks;
        answer(&mut m, ask, 9, Ok("[]"));
        assert!(m.inline_input.is_none());
    }

    #[test]
    fn a_to_do_starts_a_task_with_its_words_and_keeps_the_line_being_written() {
        let mut m = with_actions();
        user(&mut m, Action::OpenCompose { text: "half a thought".into() });
        let start = act(&m, Some("call"), 0);
        assert_eq!(ran(&user(&mut m, start)), "", "no run of bun");
        assert_eq!(m.compose_line().map(String::as_str), Some("call"));
        assert!(!m.own_presses() && m.own_lines(0)[1].check == Some(false));
        assert_eq!(m.compose_kept.as_ref().map(|kept| kept.line.text()), Some("half a thought"));
    }

    #[test]
    fn a_sections_own_actions_are_its_header_and_its_rows_while_it_is_empty() {
        let mut m = Model::default();
        let mut mine = own("Mine");
        mine.actions = serde_json::from_str(
            r#"[{"title": "New project…", "press": {"run": "make"}, "input": {"hint": "Project name"}},
                {"title": "Read more", "open": "https://example.com/"}]"#,
        )
        .unwrap();
        on(&mut m, "a", &[]);
        let said = Ok(Registered { sections: vec![mine], ..Registered::default() });
        step(&mut m, Step::Ran { hash: "a".into(), said, taken: vec![] });
        open(&mut m, 0);
        assert_eq!(m.list_rows(), [], "not read yet");
        step(&mut m, Step::SectionRead);
        answer(&mut m, 1, 0, Ok("[]"));
        assert_eq!(m.list_rows(), [ListRow::Empty(0), ListRow::Empty(1)]);
        let make = act(&m, None, 0);
        user(&mut m, make);
        type_in(&mut m, "Atlas");
        assert_eq!(m.own_typing(0, None), Some("Project name"));
        assert_eq!(ran(&user(&mut m, Action::InlineSubmit)), r#"make["Atlas"]"#);
    }
}
