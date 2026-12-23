//! A file's colours while it is typed in: the last colours moved with each edit at
//! once, so no key is drawn plain; then the text coloured again off the main thread (its grammar
//! from the old tree, `Tree::edit`; else the lexer) and swapped in when ready. Edits made
//! meanwhile are moved into it at the next draw. Design: `docs/ai/editor/plan.md`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use ottospace_core::buffer::Buffer;
use tree_sitter::{InputEdit, Point, Tree};

use crate::highlight::{self, Mark};
use crate::syntax::{self, Colours};

/// Lines either side of an edit coloured on the parse's thread: about a tall screen's.
const SCREEN: usize = 120;
/// The most lines an edit's colours are moved over; past it, its changed lines wait for the parse.
const NEAR: usize = 1000;

/// What the colours are of: a grammar's tree, or the lexer's runs by line and its label.
pub(crate) enum Base {
    Tree(Rc<Colours>),
    Lexed(Rc<Vec<Vec<Mark>>>, String),
}

impl Base {
    fn line(&self, at: usize) -> Vec<Mark> {
        match self {
            Base::Tree(colours) => colours.line(at),
            Base::Lexed(lines, _) => lines.get(at).cloned().unwrap_or_default(),
        }
    }
}

/// Colours made off the main thread.
enum Made {
    Tree(Colours),
    Lexed(Vec<Vec<Mark>>),
}

/// A line's colours: the base's line, or moved there by an edit.
#[derive(Clone)]
enum Line {
    Base(usize),
    Own(Vec<Mark>),
}

pub(crate) struct Live {
    base: Base,
    /// The text `base` colours.
    based: Arc<str>,
    /// The text `lines` colour: the buffer's at `version`, none after a new base.
    text: String,
    version: Option<u64>,
    lines: Vec<Line>,
    /// Colours being made for a text.
    making: Option<Receiver<(Option<Made>, Arc<str>)>>,
    /// The buffer's version being coloured.
    sent: Option<u64>,
    /// The last text could not be parsed: `base`'s parts are where they were in another.
    unparsed: bool,
}

impl Live {
    pub(crate) fn new(base: Base, based: Arc<str>) -> Self {
        let (text, lines) = (based.to_string(), identity(&based));
        Live { base, based, text, version: None, lines, making: None, sent: None, unparsed: false }
    }

    /// The parts of the text its colours are of.
    pub(crate) fn outline(&self) -> Option<Arc<[ottospace_core::outline::Outline; 2]>> {
        match &self.base {
            Base::Tree(_) if self.unparsed => Some(Arc::default()),
            Base::Tree(colours) => Some(colours.outline.clone()),
            Base::Lexed(..) => None,
        }
    }

    /// Line `at`'s runs, by byte within it.
    pub(crate) fn line(&self, at: usize) -> Vec<Mark> {
        match self.lines.get(at) {
            Some(Line::Base(n)) => self.base.line(*n),
            Some(Line::Own(marks)) => marks.clone(),
            None => Vec::new(),
        }
    }

    /// Up to `buffer`'s text: its change since moved in, and colours made for it if none are on
    /// their way.
    pub(crate) fn follow(&mut self, buffer: &Buffer) {
        if self.version == Some(buffer.version()) {
            return;
        }
        self.version = Some(buffer.version());
        let now = buffer.text();
        let (at, removed, inserted) = splice(&self.text, now);
        if removed + inserted > 0 {
            self.moved(buffer, at, removed, inserted);
            self.text.replace_range(at..at + removed, &now[at..at + inserted]);
        }
        if self.making.is_none() && *self.based != *self.text {
            self.make();
        }
    }

    /// Colours made off the main thread, if ready: the base from now on. True if taken.
    pub(crate) fn take(&mut self) -> bool {
        let Some(making) = &self.making else { return false };
        let (made, text) = match making.try_recv() {
            Ok(made) => made,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => (None, self.based.clone()),
        };
        self.making = None;
        self.unparsed = made.is_none();
        // None: past its budget. The moved colours stay; a text changed since is tried.
        let Some(made) = made else {
            if self.sent != self.version {
                self.version = None;
            }
            return true;
        };
        self.base = match (made, &self.base) {
            (Made::Tree(colours), _) => Base::Tree(Rc::new(colours)),
            (Made::Lexed(lines), Base::Lexed(_, label)) => Base::Lexed(Rc::new(lines), label.clone()),
            (Made::Lexed(_), Base::Tree(_)) => return true,
        };
        (self.text, self.lines, self.version) = (text.to_string(), identity(&text), None);
        self.based = text;
        true
    }

    /// The text as it is now coloured off the main thread.
    fn make(&mut self) {
        let (send, made) = channel();
        let text: Arc<str> = Arc::from(self.text.as_str());
        let old = self.based.clone();
        let job = match &self.base {
            Base::Tree(colours) => Ok((colours.lang(), colours.tree().clone())),
            Base::Lexed(_, label) => Err(label.clone()),
        };
        std::thread::spawn(move || {
            let made = match job {
                Ok((lang, tree)) => reparse(lang, tree, &old, &text).map(Made::Tree),
                Err(label) => Some(Made::Lexed(highlight::by_line(&text, &highlight::marks(&label, &text)))),
            };
            let _ = send.send((made, text));
            ottospace_mac::wake::post();
        });
        (self.making, self.sent) = (Some(made), self.version);
    }

    /// The lines an edit touched: one whose text is unchanged keeps its colours (two edits far
    /// apart seen as one), the others' moved with it (`shift`). Lines after keep theirs.
    fn moved(&mut self, buffer: &Buffer, at: usize, removed: usize, inserted: usize) {
        let (old, new) = (&self.text, buffer.text());
        let first = buffer.line_of(at);
        let start = buffer.line_start(first);
        let last = (first + old[at..at + removed].matches('\n').count() + 1).min(self.lines.len());
        let end = old[at + removed..].find('\n').map_or(old.len(), |n| at + removed + n);
        let new_end = end + inserted - removed;
        let olds: Vec<&str> = old[start..end].split('\n').collect();
        // Moved only near the edit: a whole file replaced is not coloured on the main thread.
        let mut shifted = Vec::new();
        if olds.len() <= NEAR {
            let mut marks = Vec::new();
            let mut from = 0;
            for (n, line) in olds.iter().enumerate() {
                let moved =
                    self.line(first + n).into_iter().map(|(run, token)| (run.start + from..run.end + from, token));
                marks.extend(moved);
                from += line.len() + 1;
            }
            let marks = shift(&marks, at - start, removed, &new[at..at + inserted]);
            shifted = highlight::by_line(&new[start..new_end], &marks);
        }
        // Each old line by its text, in order: a new line takes the first unused one after the last taken.
        let mut by_text: HashMap<&str, Vec<usize>> = HashMap::new();
        for (n, line) in olds.iter().enumerate() {
            by_text.entry(line).or_default().push(n);
        }
        let mut next = 0;
        let lines: Vec<Line> = (new[start..new_end].split('\n').enumerate())
            .map(|(n, line)| {
                let same = by_text.get(line).and_then(|at| at.get(at.partition_point(|j| *j < next)));
                match same.and_then(|j| Some((j, self.lines.get(first + j)?))) {
                    Some((j, kept)) => {
                        next = j + 1;
                        kept.clone()
                    }
                    None => Line::Own(shifted.get(n).cloned().unwrap_or_default()),
                }
            })
            .collect();
        self.lines.splice(first.min(last)..last, lines);
    }
}

/// One `Base` line per line of `text`, as the buffer counts them.
fn identity(text: &str) -> Vec<Line> {
    (0..text.matches('\n').count() + 1).map(Line::Base).collect()
}

/// `marks` (by byte, in order) moved by an edit: at `at`, `removed` bytes gave way to `inserted`.
/// Runs before stay and runs after move. A run the edit is inside stretches over what was typed,
/// as does one it continues (letters typed at a word's end); what was removed takes its colour.
pub(crate) fn shift(marks: &[Mark], at: usize, removed: usize, inserted: &str) -> Vec<Mark> {
    let (end, landed) = (at + removed, at + inserted.len());
    let continues = inserted.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let after = |x: usize| x + inserted.len() - removed;
    let moved = |(run, token): &Mark| {
        let run = match () {
            _ if run.end < at || (run.end == at && !continues) => run.clone(),
            _ if run.start >= end => after(run.start)..after(run.end),
            _ => {
                let start = if run.start < at { run.start } else { landed };
                start..if run.end > end { after(run.end) } else { landed }
            }
        };
        (run.start < run.end).then_some((run, *token))
    };
    marks.iter().filter_map(moved).collect()
}

/// Where `new` differs from `old`, as one span on characters: `old[at..at + removed]` is now
/// `new[at..at + inserted]`. None removed or inserted when they are the same.
pub(crate) fn splice(old: &str, new: &str) -> (usize, usize, usize) {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut at = same(a.chunks(4096), b.chunks(4096), |x, y| x.iter().zip(y).take_while(|(p, q)| p == q).count());
    while !old.is_char_boundary(at) {
        at -= 1;
    }
    let back = |x: &[u8], y: &[u8]| x.iter().rev().zip(y.iter().rev()).take_while(|(p, q)| p == q).count();
    let mut tail = same(a[at..].rchunks(4096), b[at..].rchunks(4096), back);
    while !old.is_char_boundary(old.len() - tail) {
        tail -= 1;
    }
    (at, old.len() - tail - at, new.len() - tail - at)
}

/// How many bytes the pieces have in common from their first, compared a piece at a time.
fn same<'a>(
    a: impl Iterator<Item = &'a [u8]>,
    b: impl Iterator<Item = &'a [u8]>,
    within: impl Fn(&[u8], &[u8]) -> usize,
) -> usize {
    let mut n = 0;
    for (x, y) in a.zip(b) {
        if x != y {
            return n + within(x, y);
        }
        n += x.len();
    }
    n
}

/// `text`'s tree `old` of `was`, edited to `text` and parsed again from it; its colours near the
/// edit made now (`Colours::warm`).
fn reparse(lang: ottospace_core::viewer::Lang, mut old: Tree, was: &str, text: &str) -> Option<Colours> {
    let (at, removed, inserted) = splice(was, text);
    old.edit(&InputEdit {
        start_byte: at,
        old_end_byte: at + removed,
        new_end_byte: at + inserted,
        start_position: point(was, at),
        old_end_position: point(was, at + removed),
        new_end_position: point(text, at + inserted),
    });
    let tree = syntax::reparse(lang, text, &old, syntax::deadline(syntax::BUDGET))?;
    let colours = Colours::new(lang, tree, text.to_string()).outlined();
    let row = point(text, at).row;
    colours.warm(row.saturating_sub(SCREEN)..row + SCREEN);
    Some(colours)
}

fn point(text: &str, at: usize) -> Point {
    let before = &text[..at];
    Point { row: before.matches('\n').count(), column: at - before.rfind('\n').map_or(0, |n| n + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::Token::{self, Comment, Keyword, String as Str};
    use ottospace_core::viewer::Lang;

    fn k(range: std::ops::Range<usize>, token: Token) -> Mark {
        (range, token)
    }

    #[test]
    fn a_run_before_stays_and_one_after_moves() {
        let marks = [k(0..2, Keyword), k(10..14, Str)];
        // `x` typed at 5, between them.
        assert_eq!(shift(&marks, 5, 0, "x"), [k(0..2, Keyword), k(11..15, Str)]);
        // Typed at a run's start: it moves, the new letter plain.
        assert_eq!(shift(&marks, 10, 0, "x"), [k(0..2, Keyword), k(11..15, Str)]);
        // Three deleted before it.
        assert_eq!(shift(&marks, 4, 3, ""), [k(0..2, Keyword), k(7..11, Str)]);
    }

    #[test]
    fn typed_inside_a_run_or_at_a_words_end_stretches_it() {
        let marks = [k(0..2, Keyword), k(10..14, Str)];
        assert_eq!(shift(&marks, 12, 0, "ab"), [k(0..2, Keyword), k(10..16, Str)]);
        assert_eq!(shift(&marks, 2, 0, "x"), [k(0..3, Keyword), k(11..15, Str)], "`fn` to `fnx`");
        assert_eq!(shift(&marks, 2, 0, " "), [k(0..2, Keyword), k(11..15, Str)], "a space is not the word's");
    }

    #[test]
    fn deleted_over_a_run_cuts_or_drops_it() {
        let marks = [k(0..2, Keyword), k(10..14, Str)];
        // Its last two and the space after: cut.
        assert_eq!(shift(&marks, 12, 3, ""), [k(0..2, Keyword), k(10..12, Str)]);
        // Its first two and the space before: what is left starts at the edit.
        assert_eq!(shift(&marks, 9, 3, ""), [k(0..2, Keyword), k(9..11, Str)]);
        // All of it, and some either side: gone.
        assert_eq!(shift(&marks, 9, 6, ""), [k(0..2, Keyword)]);
        // Replaced inside: the new text takes its colour.
        assert_eq!(shift(&marks, 11, 2, "xyz"), [k(0..2, Keyword), k(10..15, Str)]);
    }

    /// Two edits far apart seen in one draw (a pane off show, a result for an older text): the
    /// lines between keep their colours.
    #[test]
    fn lines_between_two_edits_keep_their_colours() {
        let text = "// one\nfn keep() {}\n// two\n";
        let tree = syntax::parse(Lang::Rust, text, syntax::deadline(syntax::BUDGET)).unwrap();
        let mut live = Live::new(Base::Tree(Rc::new(Colours::new(Lang::Rust, tree, text.into()))), text.into());
        let mut buffer = Buffer::new(text);
        buffer.replace(2..2, "x");
        let end = buffer.text().len() - 1;
        buffer.replace(end..end, "y");
        live.follow(&buffer);
        let tokens: Vec<Token> = live.line(1).into_iter().map(|(_, t)| t).collect();
        assert!(tokens.contains(&Keyword) && tokens.contains(&Token::Function), "{tokens:?}");
    }

    #[test]
    fn a_splice_is_where_the_texts_differ_on_characters() {
        assert_eq!(splice("fn a() {}", "fn a() {}"), (9, 0, 0));
        assert_eq!(splice("fn a() {}", "fn ab() {}"), (4, 0, 1));
        assert_eq!(splice("fn ab() {}", "fn a() {}"), (4, 1, 0));
        // `é` to `è`: one character, though their first bytes agree.
        assert_eq!(splice("café!", "cafè!"), (3, 2, 2));
        let long = "x".repeat(10_000);
        assert_eq!(splice(&format!("{long}a{long}"), &format!("{long}bc{long}")), (10_000, 1, 2));
    }

    /// A Rust file typed in: every line keeps its colours at once, across lines too; made
    /// again, the new text is the grammar's.
    #[test]
    fn typed_lines_keep_their_colours_until_made_again() {
        let text = "fn sow() {\n    let a = \"kale\";\n}\n// done\n";
        let tree = syntax::parse(Lang::Rust, text, syntax::deadline(syntax::BUDGET)).unwrap();
        let mut live = Live::new(Base::Tree(Rc::new(Colours::new(Lang::Rust, tree, text.into()))), text.into());
        let mut buffer = Buffer::new(text);
        let word = |live: &Live, buffer: &Buffer, line: usize, token: Token| -> Vec<String> {
            let shown = buffer.line(line);
            live.line(line).into_iter().filter(|(_, t)| *t == token).map(|(r, _)| shown[r].to_string()).collect()
        };
        // A new line typed inside the string, and one after `let a = ...;`.
        let inside = text.find("kale").unwrap() + 2;
        buffer.replace(inside..inside, "le\nka");
        live.follow(&buffer);
        let end = buffer.text().find(";\n").unwrap() + 1;
        buffer.replace(end..end, "\n    let b = 1;");
        live.follow(&buffer);
        assert_eq!(word(&live, &buffer, 0, Keyword), ["fn"]);
        assert_eq!(word(&live, &buffer, 1, Str), ["\"kale"], "the string stretched");
        assert_eq!(word(&live, &buffer, 2, Str), ["kale\""]);
        assert!(word(&live, &buffer, 3, Keyword).is_empty(), "new text plain until made again");
        assert_eq!(word(&live, &buffer, 5, Comment), ["// done"], "a line after, moved down");
        // Made again, for the first edit then for both: the new line's `let` is the grammar's.
        while live.making.is_some() {
            while !live.take() {
                std::thread::yield_now();
            }
            live.follow(&buffer);
        }
        assert_eq!(word(&live, &buffer, 3, Keyword), ["let"]);
        assert_eq!(word(&live, &buffer, 5, Comment), ["// done"]);
    }
}
