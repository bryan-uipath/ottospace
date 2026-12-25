//! A viewer's cursors beside its main one (`Viewer::caret`): where each is, and those that meet made
//! one. Every key runs at each: `model/cursors.rs`. Design: `docs/ai/editor/cursors-mockup.html`.

use crate::buffer::{Buffer, Splice};
use crate::caret::{self, Caret};
use crate::vim_op::Region;
use serde::{Serialize, Serializer};
use std::ops::Range;

/// What an operator takes at a cursor, found before any of them changed the text; `None`: nothing.
type Taken = Option<(Caret, bool)>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub caret: Caret,
    /// What Replace typed over there (`Vim::replaced`), and where what it types starts (`3i`).
    pub(crate) replaced: (usize, Vec<String>),
    pub(crate) from: usize,
    pub(crate) taken: Option<Taken>,
}

/// In the state: each one's byte, the main one's not among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursors {
    /// In the order they were made; the main one was last.
    pub others: Vec<Cursor>,
    /// One of the others has its turn: the view stays with the main one, whose jumps alone are kept.
    pub(crate) aside: bool,
    /// The main one's (`Cursor::taken`).
    pub(crate) taken: Option<Taken>,
    /// Where they all were before those that take the same text were made one.
    pub(crate) before: Vec<usize>,
    /// Where ⌃N goes, while the main one selects one of them.
    pub(crate) word: Option<Word>,
    /// ⌃V's block, from its first corner to the one that moves: they are its lines'.
    pub(crate) block: Option<Block>,
    /// Where ⌥ was pressed, its line and column (of characters): a drag from it makes a column.
    pub(crate) pressed: Option<[usize; 2]>,
    /// That drag made one.
    pub(crate) dragged: bool,
}

/// Vim's block: its two corners, and their columns, which a shorter line's own end may not reach (`usize::MAX`:
/// each line's end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) caret: Caret,
    pub(crate) columns: [usize; 2],
}

/// What ⌃N found: each place it is in the text at `version`, in order; they may be over one another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Word {
    pub len: usize,
    pub places: Vec<usize>,
    pub version: u64,
}

impl Word {
    /// Its places over none of `spans`, from byte `from` on.
    pub(crate) fn free<'a>(
        &'a self,
        from: usize,
        spans: &'a [Range<usize>],
    ) -> impl Iterator<Item = Range<usize>> + 'a {
        let on = self.places.partition_point(|at| *at < from);
        let at = self.places[on..].iter().map(|at| *at..*at + self.len);
        at.filter(|at| spans.iter().all(|span| at.end <= span.start || span.end <= at.start))
    }
}

impl Serialize for Cursors {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.others.iter().map(|cursor| cursor.caret.head))
    }
}

/// `region` as a span the changes at other cursors shift.
pub(crate) fn taken(region: &Region) -> (Caret, bool) {
    (Caret::span(region.range.start, region.range.end, None), region.lines)
}

impl Cursors {
    pub fn is_empty(&self) -> bool {
        self.others.is_empty()
    }

    /// The text changed under them.
    pub(crate) fn shifted(&mut self, splices: &[Splice], buffer: &Buffer) {
        let shift = caret::shift(splices, buffer);
        for cursor in &mut self.others {
            cursor.caret = cursor.caret.shifted_by(&shift);
            for at in [&mut cursor.replaced.0, &mut cursor.from] {
                *at = shift(*at);
            }
        }
        if let Some(block) = &mut self.block {
            let was = block.caret.anchor;
            block.caret = block.caret.shifted_by(&shift);
            if was != block.caret.anchor {
                block.columns[0] = caret::column(buffer, block.caret.anchor);
            }
        }
        let taken = self.others.iter_mut().map(|cursor| &mut cursor.taken).chain([&mut self.taken]);
        for (span, _) in taken.flatten().flatten() {
            *span = span.shifted_by(&shift);
        }
    }

    /// Those that meet are one, as are those whose selections do (`selected`): `main` where it is one of
    /// them, over all they took.
    pub(crate) fn meet(&mut self, main: &mut Caret, selected: impl Fn(&Caret) -> Range<usize>) {
        let last = self.others.len();
        let mut all: Vec<(usize, Cursor)> = std::mem::take(&mut self.others).into_iter().enumerate().collect();
        all.push((last, Cursor { caret: main.clone(), ..Cursor::default() }));
        all.sort_by_key(|(made, cursor)| (selected(&cursor.caret).start, *made));
        let mut kept: Vec<(usize, Cursor)> = Vec::new();
        // How far the last kept one's selection goes.
        let mut end = 0;
        for (made, cursor) in all {
            let sel = selected(&cursor.caret);
            let met = kept.last_mut().filter(|(_, was)| {
                let empty = sel.is_empty() || selected(&was.caret).is_empty();
                sel.start < end || sel.start == end && empty
            });
            let Some(was) = met else {
                end = sel.end;
                kept.push((made, cursor));
                continue;
            };
            end = end.max(sel.end);
            let (a, b) = (was.1.caret.selection(), cursor.caret.selection());
            let (from, to) = (a.start.min(b.start), a.end.max(b.end));
            if made > was.0 {
                *was = (made, cursor);
            }
            let caret = &mut was.1.caret;
            if caret.selection() != (from..to) {
                let [anchor, head] = if caret.head < caret.anchor { [to, from] } else { [from, to] };
                *caret = Caret::span(anchor, head, None);
            }
        }
        kept.sort_by_key(|(made, _)| *made);
        if let Some((_, cursor)) = kept.pop() {
            *main = cursor.caret;
        }
        self.others = kept.into_iter().map(|(_, cursor)| cursor).collect();
    }
}
