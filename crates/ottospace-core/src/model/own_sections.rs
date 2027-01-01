//! Sections of the left rail that `config.ts`, or `config.builtins.ts`, registers (`section` in `taloplex.ts`). The file
//! gives rows; Taloplex draws them, so keys, folding and look are every section's. `rows` runs while its section is open
//! (`Effect::ConfigTsRows`), and once at the start for Taloplex's own, so a first opening has its rows; never else at rest. Titles and rows are the user's words: never in the state. Design:
//! `docs/ai/config-ts/section.md`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::config_ts::Step;
use super::{Action, Effect, Model, Section};
use crate::ax::truncate;
use crate::features::Feature;
use crate::layout::Axis;
use crate::list::{ListGroup, ListRow};
use crate::projects::{Listed, READ_EVERY_MS};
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
}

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
    /// The file a click opens, by its full path.
    pub open: Option<String>,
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

/// What a read is of: another one is due when any of it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Of {
    id: u16,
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
    /// Whose code gave them: one of the user's may take the title of Taloplex's own.
    built_in: bool,
    /// Why the last read failed: the lines are those of the one before.
    failed: Option<String>,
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
}

/// `all` as kept: the first `MOST`, cut and on one line.
pub(super) fn registered(all: Vec<OwnSection>) -> Vec<OwnSection> {
    let kept = |OwnSection { title, icon, empty }| OwnSection {
        title: truncate(&one_line(&title), TITLE),
        icon,
        empty: truncate(&one_line(&empty), TEXT),
    };
    all.into_iter().take(MOST).map(kept).collect()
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
                open: row.open.filter(|path| crate::viewer::sound(path)),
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

    /// A click or ↵ on the row `key`: its file, in a viewer.
    pub fn own_open(&self, key: &str, axis: Axis) -> Option<Action> {
        let Some(Section::Own(id)) = self.sidebar() else { return None };
        let line = self.own_held(id)?.lines.iter().find(|line| line.key == key)?;
        self.own_opens(id, line).then(|| Action::ConfigTs(Step::RowOpen { key: key.into(), axis }))
    }

    /// Whether a click on `line` opens a file: none of the workspace before, whose rows stay up while this one's are read.
    pub fn own_opens(&self, id: u16, line: &Line) -> bool {
        let ours = self.own_held(id).is_some_and(|held| held.folder.as_deref() == self.workspace_folder());
        ours && line.open.is_some()
    }

    /// What a read now would be of: the open section, else one of Taloplex's own that was never read.
    fn own_of(&self) -> Option<Of> {
        let own = match self.sidebar() {
            Some(Section::Own(id)) => self.own_section(id)?,
            _ => self.own_sections().into_iter().find(|own| own.built_in && self.own_held(own.id).is_none())?,
        };
        let hash = match own.built_in {
            true => None,
            // A text that has not said yet what it registers is not asked for rows.
            false if self.config_ts_pending() => return None,
            false => self.config_ts.on.clone(),
        };
        Some(Of { id: own.id, hash, folder: self.workspace_folder().map(String::from) })
    }

    /// Whether a section is read now: the open one as it is `opened`, as its text or the workspace changes, as the user
    /// opens a heading whose rows come later, or the `#` names it asked for change, then `READ_EVERY_MS` after the last read ended; one of Taloplex's own once, before it is opened.
    pub fn own_due(&self, opened: bool, now: u64) -> bool {
        self.own_of().is_some_and(|of| match &self.own.asked {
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
                let line = self.sidebar().and_then(|section| match section {
                    Section::Own(id) => self.own_held(id)?.lines.iter().find(|line| line.key == key),
                    _ => None,
                });
                if let Some(path) = line.and_then(|line| line.open.clone()) {
                    self.open_listed(path, axis, effects);
                }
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
                held.built_in = asked.of.hash.is_none();
                match said {
                    Ok(rows) => (held.lines, held.failed) = (flat(rows), None),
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

    /// After what is registered changed: numbers for new titles, and what is no longer there goes.
    pub(super) fn own_settle(&mut self) {
        let all = self.config_ts_sections().iter().chain(self.config_ts_sections_built_in());
        let new: Vec<String> = all.map(|own| own.title.clone()).collect();
        number(&mut self.own.titles, new);
        let live: Vec<u16> = self.own_sections().iter().map(|own| own.id).collect();
        let whose: Vec<(u16, bool)> = self.own_sections().iter().map(|own| (own.id, own.built_in)).collect();
        self.own.held.retain(|id, held| whose.contains(&(*id, held.built_in)));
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
        OwnSection { title: title.into(), icon: Icon::Book, empty: String::new() }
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
}
