//! Where vim's caret has been in a viewer: its jumps (⌃O, ⌃I, `''`), marks (`ma`) and where Insert last
//! ended (`gi`). As vim's `mark.c`: a jump is kept once a line, the newest last.

use std::collections::BTreeMap;

use crate::buffer::{Buffer, Splice, moved_rows};

/// A line and a byte in it: an edit moves its line alone.
pub(crate) type Place = [usize; 2];

/// Jumps kept, as vim's `JUMPLISTSIZE`.
const MOST: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Places {
    jumps: Vec<Place>,
    /// The jump the caret is at, going back; past the last, at none.
    at: usize,
    /// Where the last jump was from, and the one before it: `''`.
    from: Place,
    before: Place,
    marks: BTreeMap<char, Place>,
    /// Where Insert last ended.
    pub(crate) typed: Option<Place>,
}

pub(crate) fn place(buffer: &Buffer, at: usize) -> Place {
    let line = buffer.line_of(at);
    [line, at - buffer.line_start(line)]
}

/// The byte of `place`, on a line vim goes to.
pub(crate) fn byte(buffer: &Buffer, [line, column]: Place) -> usize {
    let line = line.min(crate::vim_edit::last_line(buffer));
    buffer.snap(buffer.line_start(line) + column.min(buffer.line(line).len()))
}

impl Places {
    /// The caret jumps from `from` to `to`.
    pub(crate) fn jumped(&mut self, from: Place, to: Place) {
        self.keep(from);
        if self.from == to {
            self.from = self.before;
        }
    }

    fn keep(&mut self, from: Place) {
        (self.before, self.from) = (self.from, from);
        self.jumps.push(from);
        if self.jumps.len() > MOST {
            self.jumps.remove(0);
        }
        self.at = self.jumps.len();
    }

    /// ⌃O (`back`) or ⌃I from `here`, `count` jumps on. `None`: none that way.
    pub(crate) fn jump(&mut self, here: Place, back: bool, count: usize) -> Option<Place> {
        self.once();
        let to = |at: usize| if back { at.checked_sub(count) } else { at.checked_add(count) };
        to(self.at).filter(|at| *at < self.jumps.len())?;
        if self.at == self.jumps.len() {
            self.keep(here);
            self.at -= 1;
        }
        self.at = to(self.at)?;
        self.jumps.get(self.at).copied()
    }

    /// Each line's last jump alone.
    fn once(&mut self) {
        let last = |n: &usize| !self.jumps[n + 1..].iter().any(|later| later[0] == self.jumps[*n][0]);
        let kept: Vec<usize> = (0..self.jumps.len()).filter(last).collect();
        self.at = kept.iter().filter(|n| **n < self.at).count();
        self.jumps = kept.iter().map(|n| self.jumps[*n]).collect();
    }

    pub(crate) fn mark(&mut self, name: char, at: Place) {
        match name {
            '\'' | '`' => self.keep(at),
            _ => drop(self.marks.insert(name, at)),
        }
    }

    pub(crate) fn marked(&self, name: char) -> Option<Place> {
        if matches!(name, '\'' | '`') { Some(self.from) } else { self.marks.get(&name).copied() }
    }

    /// Its text's lines moved. A line taken out: its marks go with it, a jump stays where it was.
    pub(crate) fn moved(&mut self, splices: &[Splice]) {
        let now = |[line, column]: Place| match moved_rows(splices, [line as u32; 2]).0 {
            Ok([line, _]) => Ok([line as usize, column]),
            Err(line) => Err([line as usize, column]),
        };
        for jump in [&mut self.from, &mut self.before].into_iter().chain(&mut self.jumps) {
            *jump = now(*jump).unwrap_or_else(|was| was);
        }
        self.marks.retain(|_, at| now(*at).map(|now| *at = now).is_ok());
        self.typed = self.typed.and_then(|at| now(at).ok());
    }
}
