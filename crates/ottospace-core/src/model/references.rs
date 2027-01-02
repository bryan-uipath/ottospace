//! Where a name is used across its repository (⇧F12, vim's `gr`): asked as a definition is, listed in the palette, each
//! gone to as a definition, so the way back is the same.

use std::collections::BTreeMap;

use super::language::{Asked, Hover, Shows, Spot, Want, units_in};
use super::rail_review::RAIL;
use super::{Action, Effect, Model, short};
use crate::transcript::clean;

/// The most of an answer that is read. The shell sends one more to say there are more.
pub const MOST: usize = 2_000;
/// The most rows drawn at once: more typed finds the rest.
const ROWS: usize = 200;
/// The characters a row shows before the name, and in all.
const BEFORE: usize = 40;
const LINE: usize = 240;
const BUSY: &str = "Something else is open in the main window. Close it, then ask again.";

/// One as the shell read it: `line` is its line's text (none, longer than `language::LONGEST`), `ends` the column after the name, as `at.column`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub at: Spot,
    pub ends: u32,
    pub line: String,
}

/// A line that names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The first there.
    spot: Spot,
    /// Its file from the checkout, and its line from 1: `src/a.ts:12`.
    pub place: String,
    pub text: String,
    /// The name's characters in `text`, each time it is there.
    pub lit: Vec<usize>,
    /// The place and the whole line, to search.
    lower: String,
}

/// The palette's list.
#[derive(Clone, Debug, PartialEq)]
pub struct References {
    pub word: String,
    /// Where it is defined (F12, if that is several places), not used.
    pub defined: bool,
    from: Asked,
    pub rows: Vec<Row>,
    /// The server named more than `MOST`.
    pub more: bool,
}

impl References {
    /// The rows with every word of `query` in their place or line, in their order: those drawn, and how many there are.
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

/// The characters of `text` that the words of `query` are, as `matches` finds them.
pub fn typed_in(text: &str, query: &str) -> Vec<usize> {
    let lower = |text: &str| text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<char>>();
    let text = lower(text);
    let words = query.split_whitespace().map(lower);
    let at = |word: Vec<char>| {
        let starts = (0..text.len()).filter(|at| text[*at..].starts_with(&word));
        starts.flat_map(|at| at..at + word.len()).collect::<Vec<usize>>()
    };
    words.flat_map(at).collect()
}

/// `line` with its hidden characters written out: whole, then as drawn, around its first name, and which of those
/// characters are a name.
fn cut(line: &str, names: &[[u32; 2]], utf16: bool) -> (String, String, Vec<usize>) {
    let (mut whole, mut lit) = (Vec::new(), Vec::new());
    let mut read = line.len() - line.trim_start().len();
    for columns in names {
        let [from, to] = columns.map(|at| line.floor_char_boundary(units_in(line, at as usize, utf16)));
        if from < read || to < from {
            continue;
        }
        whole.extend(clean(&line[read..from]).chars());
        let start = whole.len();
        whole.extend(clean(&line[from..to]).chars());
        lit.extend(start..whole.len());
        read = to;
    }
    whole.extend(clean(line[read..].trim_end()).chars());
    let far = lit.first().map_or(0, |first| first.saturating_sub(BEFORE));
    let mark = usize::from(far > 0);
    let text = (far > 0).then_some('…').into_iter().chain(whole[far..].iter().copied()).take(LINE).collect();
    let lit = lit.into_iter().map(|at| at - far + mark).filter(|at| *at < LINE).collect();
    (whole.into_iter().collect(), text, lit)
}

impl Model {
    /// The answer to a `Want::References`, or to a `Want::Definition` of several places: listed in the palette, if the user is still where they asked.
    pub(super) fn references_found(
        &mut self,
        ask: u64,
        said: Result<Vec<Reference>, String>,
        effects: &mut Vec<Effect>,
    ) {
        let listed = |want| matches!(want, Want::References | Want::Definition);
        let asked = |hover: &&mut Hover| hover.ask == ask && listed(hover.want) && hover.shows == Shows::Waiting;
        let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
        let mut found = match said {
            Ok(found) if found.is_empty() => return hover.shows = Shows::Nothing,
            Ok(found) => found,
            Err(why) => return hover.shows = Shows::Failed(why),
        };
        let Some(mut hover) = self.language.hover.take().filter(|hover| self.keyboard_viewer() == Some(hover.pane))
        else {
            return;
        };
        let Some((from, word)) = self.asked_at(&hover) else { return };
        // The palette is in the panes' window: from the code view on another display, the keyboard goes there.
        let apart = from.pane == RAIL && !self.code_here();
        if apart && self.compose.is_some() {
            self.put_compose_aside();
        }
        if self.waits(&Action::PaletteOpen).is_some() {
            hover.shows = Shows::Past(BUSY);
            self.language.hover = Some(hover);
            return;
        }
        let more = found.len() > MOST;
        found.truncate(MOST);
        let checkout = self.language.on(&from.spot.file).map(|place| place.checkout.clone()).unwrap_or_default();
        // By line, those of the file asked in first.
        let mut lines: BTreeMap<(bool, String, u32), Vec<Reference>> = BTreeMap::new();
        for one in found {
            let key = (one.at.file != from.spot.file, one.at.file.clone(), one.at.line);
            lines.entry(key).or_default().push(one);
        }
        let rows = lines.into_iter().map(|((_, file, line), mut on)| {
            on.sort_by_key(|one| (one.at.column, one.ends));
            let names: Vec<[u32; 2]> = on.iter().map(|one| [one.at.column, one.ends]).collect();
            let first = on.swap_remove(0);
            let (whole, text, lit) = cut(&first.line, &names, first.at.utf16);
            let own = file.strip_prefix(&checkout).and_then(|path| path.strip_prefix('/'));
            let path = own.map_or_else(|| short(self.home.as_deref(), &file), str::to_string);
            let place = clean(&format!("{path}:{}", line.saturating_add(1)));
            let lower = format!("{place} {whole}").to_lowercase();
            Row { spot: first.at, place, text, lit, lower }
        });
        let rows = rows.collect();
        if apart {
            self.rail_keys_told(false, effects);
            effects.push(Effect::PanesKeys);
        }
        self.act(Action::PaletteOpen, effects);
        if let Some(palette) = &mut self.palette {
            palette.references = Some(References { word, defined: hover.want == Want::Definition, from, rows, more });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_before_its_first_name_with_each_lit() {
        let lit = |(_, text, lit): &(String, String, Vec<usize>)| {
            lit.iter().map(|at| text.chars().nth(*at).unwrap()).collect::<String>()
        };
        let two = cut("\ttide(tide);  ", &[[1, 5], [1, 5], [6, 10]], false);
        assert_eq!((two.1.as_str(), lit(&two).as_str()), ("tide(tide);", "tidetide"));
        // Over 40 before it: the name is still in sight; the whole line is searched.
        let line = format!("{}tide{}end", "é".repeat(60), " ".repeat(300));
        let far = cut(&line, &[[60, 64]], true);
        assert!(far.1.starts_with("…é") && lit(&far) == "tide" && far.2[0] == 41);
        assert!(far.1.chars().count() <= LINE && far.0.ends_with("end"));
        let hidden = cut("a\u{202e}tide", &[[4, 8]], false);
        assert_eq!((hidden.1.as_str(), lit(&hidden).as_str()), ("a\\u{202e}tide", "tide"));
        // Columns that are of no such line.
        assert_eq!(cut("", &[[3, 7]], true), Default::default());
        assert!(cut("tide", &[[3, 1]], true).2.is_empty());
    }

    #[test]
    fn typed_words_are_lit_where_they_are() {
        assert_eq!(typed_in("src/Tide.ts:1", "tide .TS"), [4, 5, 6, 7, 8, 9, 10]);
        assert!(typed_in("a.ts", "nowhere").is_empty());
    }
}
