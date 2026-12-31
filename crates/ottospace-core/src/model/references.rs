//! Where a name is used across its repository (⇧F12, vim's `gr`): asked as a definition is, listed in the palette, each
//! gone to as a definition, so the way back is the same.

use super::language::{Hover, LONGEST, Shows, Spot, units_in};
use super::rail_review::RAIL;
use super::{Action, Effect, Model, short};

/// The most of an answer that is listed.
pub const MOST: usize = 2_000;
/// The most rows drawn at once: more typed finds the rest.
const ROWS: usize = 200;
/// The characters a row shows before the name, and in all.
const BEFORE: usize = 40;
const LINE: usize = 240;

/// One as the shell read it: `line` is its line's text (none, longer than `LONGEST`), `ends` the column after the name, as `at.column`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub at: Spot,
    pub ends: u32,
    pub line: String,
}

/// One as listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    spot: Spot,
    /// Its file from the checkout, and its line from 1: `src/a.ts:12`.
    pub place: String,
    pub text: String,
    /// The name's characters in `text`.
    pub lit: Vec<usize>,
    lower: String,
}

/// The palette's list.
#[derive(Clone, Debug, PartialEq)]
pub struct References {
    pub word: String,
    from: Hover,
    pub rows: Vec<Row>,
}

impl References {
    /// The rows with every word of `query` in their place or text, in their order: those drawn, and how many there are.
    pub fn matches(&self, query: &str) -> (Vec<&Row>, usize) {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<&Row> =
            self.rows.iter().filter(|row| words.iter().all(|word| row.lower.contains(word))).collect();
        let all = found.len();
        found.truncate(ROWS);
        (found, all)
    }
}

/// `line` around its name, from its first character that is no space, and which of those characters the name is.
fn cut(line: &str, columns: [u32; 2], utf16: bool) -> (String, Vec<usize>) {
    // A minified one: only its place is listed.
    if line.len() > LONGEST {
        return Default::default();
    }
    let [from, to] = columns.map(|at| line.floor_char_boundary(units_in(line, at as usize, utf16)));
    let before: Vec<char> = line[..from].trim_start().chars().collect();
    let far = before.len().saturating_sub(BEFORE);
    // Whole, if it nearly fits.
    let far = if far > BEFORE { far } else { 0 };
    let start = before.len() - far + usize::from(far > 0);
    let rest = before[far..].iter().copied().chain(line[from..].chars());
    let text = (far > 0).then_some('…').into_iter().chain(rest).take(LINE);
    let text: String = text.map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name = line.get(from..to).unwrap_or_default().chars().count();
    (text.trim_end().to_string(), (start..(start + name).min(LINE)).collect())
}

impl Model {
    /// The answer to a `Want::References`: listed in the palette, if the user is still where they asked.
    pub(super) fn references_found(
        &mut self,
        ask: u64,
        said: Result<Vec<Reference>, String>,
        effects: &mut Vec<Effect>,
    ) {
        let asked = |hover: &&mut Hover| hover.ask == ask && hover.shows == Shows::Waiting;
        let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
        let found = match said {
            Ok(found) if found.is_empty() => return hover.shows = Shows::Nothing,
            Ok(found) => found,
            Err(why) => return hover.shows = Shows::Failed(why),
        };
        let Some(from) = self.language.hover.take().filter(|hover| self.keyboard_viewer() == Some(hover.pane)) else {
            return;
        };
        let checkout = self.language.on(&from.file).map(|place| place.checkout.clone()).unwrap_or_default();
        let mut rows: Vec<Row> = (found.into_iter())
            .map(|Reference { at, ends, line }| {
                let (text, lit) = cut(&line, [at.column, ends], at.utf16);
                let own = at.file.strip_prefix(&checkout).and_then(|path| path.strip_prefix('/'));
                let path = own.map_or_else(|| short(self.home.as_deref(), &at.file), str::to_string);
                let place = format!("{path}:{}", at.line.saturating_add(1));
                let lower = format!("{place} {text}").to_lowercase();
                Row { spot: at, place, text, lit, lower }
            })
            .collect();
        // Those of the file asked in first.
        let key = |row: &Row| (row.spot.file != from.file, row.spot.file.clone(), row.spot.line, row.spot.column);
        rows.sort_by_cached_key(key);
        rows.dedup_by(|a, b| a.spot == b.spot);
        let name = |row: &Row| row.lit.iter().filter_map(|at| row.text.chars().nth(*at)).collect::<String>();
        let word = rows.iter().map(name).find(|name| !name.is_empty()).unwrap_or_default();
        // The palette is in the panes' window: from the code view on another display, the keyboard goes there.
        if from.pane == RAIL && !self.code_here() {
            self.rail_keys_told(false, effects);
            effects.push(Effect::PanesKeys);
        }
        self.act(Action::PaletteOpen, effects);
        if let Some(palette) = &mut self.palette {
            palette.references = Some(References { word, from, rows });
        }
    }

    /// Row `at` of the list is gone to. Nothing there: it stays open.
    pub(super) fn reference_choose(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let Some(palette) = &self.palette else { return };
        let Some(list) = &palette.references else { return };
        let Some(to) = list.matches(palette.query.text()).0.get(at).map(|row| row.spot.clone()) else { return };
        let from = list.from.clone();
        self.palette = None;
        self.palette_closed(effects);
        self.definition_go(from, to, effects);
    }

    /// The list closed with none chosen: the keyboard back to the code view, if it was asked there.
    pub(super) fn references_left(&mut self, list: Option<References>, effects: &mut Vec<Effect>) {
        if self.by_user && !self.code_here() && list.is_some_and(|list| list.from.pane == RAIL) {
            self.code_return(effects);
        }
    }
}
