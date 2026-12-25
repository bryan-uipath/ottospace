//! What vim's operators (`d`, `c`, `y`) take of a `Buffer`, and what `p` puts back: pure ranges,
//! the model edits. Vim's own exceptions (`cw`, `dw` at a line's end) as in its `do_pending_operator`.

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::Buffer;
use crate::caret;
use crate::vim_edit::{self, Motion};
use crate::vim_object::{self, Object};

/// `d`, `c`, `y`, `>`, `<`, `gu`, `gU`, `g~`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Delete,
    Change,
    Yank,
    Right,
    Left,
    Lower,
    Upper,
    Swap,
}

impl Op {
    pub fn of(key: &str) -> Option<Op> {
        match key {
            "d" => Some(Op::Delete),
            "c" => Some(Op::Change),
            "y" => Some(Op::Yank),
            ">" => Some(Op::Right),
            "<" => Some(Op::Left),
            _ => None,
        }
    }

    /// The case operator `key` names after a `g`.
    pub fn case(key: &str) -> Option<Op> {
        match key {
            "u" => Some(Op::Lower),
            "U" => Some(Op::Upper),
            "~" => Some(Op::Swap),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Op::Delete => "d",
            Op::Change => "c",
            Op::Yank => "y",
            Op::Right => ">",
            Op::Left => "<",
            Op::Lower => "gu",
            Op::Upper => "gU",
            Op::Swap => "g~",
        }
    }
}

/// What an operator is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    Motion(Motion),
    /// `d/text↵`, `dn`.
    Search {
        text: String,
        whole: bool,
        forward: bool,
    },
    /// `diw`, `ya(`: a text object, with what is round it if `around`.
    Object {
        object: Object,
        around: bool,
    },
    /// `dd`: whole lines.
    Lines,
    /// Visual's selection; `lines`: every line it touches (`D`, `Y`, `C`).
    Selection {
        lines: bool,
    },
}

/// Text an operator takes: `lines`, whole ones, their breaks too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub range: Range<usize>,
    pub lines: bool,
}

/// What `y`, `d` or `c` took last, for `p`. Never in the state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub lines: bool,
}

/// Lines `a` to `b` whole.
pub fn lines(buffer: &Buffer, a: usize, b: usize) -> Region {
    Region { range: buffer.line_start(a)..buffer.line_start(b + 1), lines: true }
}

/// Where line `line`'s text ends, before its break.
pub(crate) fn line_end(buffer: &Buffer, line: usize) -> usize {
    buffer.line_start(line) + buffer.line(line).len()
}

/// How many bytes of line `line` are its indent.
fn indent(buffer: &Buffer, line: usize) -> usize {
    vim_edit::blanks(buffer.line(line))
}

/// What `op` takes with the caret at `at`. `None`: the motion goes nowhere, and nothing is done.
pub fn region(buffer: &Buffer, at: usize, op: Op, over: &Over, count: Option<u32>) -> Option<Region> {
    let times = count.unwrap_or(1).max(1) as usize;
    let (line, last) = (buffer.line_of(at), vim_edit::last_line(buffer));
    if line > last {
        return None;
    }
    let chars = |a: usize, b: usize| Region { range: a.min(b)..a.max(b), lines: false };
    let motion = match over {
        Over::Lines if line == last && times > 1 => return None,
        Over::Lines => return Some(lines(buffer, line, (line + times - 1).min(last))),
        Over::Selection { .. } => return None,
        Over::Search { text, whole, forward } => {
            let to = vim_edit::find(buffer, at, text, *whole, *forward, count)?;
            return Some(exclusive(buffer, chars(at, to), op));
        }
        Over::Object { object, around } => {
            let taken = vim_object::object(buffer, None, false, at, *object, *around, count)?;
            let end = if taken.exclusive { exclusive } else { whole };
            return Some(if taken.region.lines { taken.region } else { end(buffer, taken.region, op) });
        }
        Over::Motion(motion) => *motion,
    };
    let to = || vim_edit::moved(buffer, at, None, motion, count).0;
    // On the character it goes to, that one is taken too.
    let through = |to: usize| chars(at.min(to), vim_edit::next(buffer, at.max(to)).min(buffer.text().len()));
    let taken = match motion {
        Motion::Down | Motion::NextLine if line == last => return None,
        Motion::Down | Motion::NextLine => return Some(lines(buffer, line, (line + times).min(last))),
        Motion::Up | Motion::PrevLine if line == 0 => return None,
        Motion::Up | Motion::PrevLine => return Some(lines(buffer, line.saturating_sub(times), line)),
        // Rows as shown are the view's: no operator takes them yet. `H` comes as a line of the file's.
        Motion::RowDown | Motion::RowUp | Motion::Seen(_) | Motion::Mark { .. } => return None,
        Motion::At { at: to, lines: false } => chars(at, to),
        Motion::LineEnd | Motion::LastNonBlank | Motion::ThisLine if line == last && times > 1 => return None,
        Motion::Top | Motion::Bottom | Motion::ThisLine | Motion::At { .. } => {
            let to = buffer.line_of(to());
            return Some(lines(buffer, line.min(to), line.max(to)));
        }
        // Past 100: no line, as in vim.
        Motion::Pair if count.is_some_and(|share| share > 100) => return None,
        Motion::Pair if count.is_some() => {
            let to = buffer.line_of(to());
            return Some(lines(buffer, line.min(to), line.max(to)));
        }
        Motion::Right => {
            let end = line_end(buffer, line);
            let to = buffer.text()[at..end].grapheme_indices(true).nth(times).map_or(end, |(i, _)| at + i);
            return Some(chars(at, to));
        }
        Motion::Word | Motion::BigWord => word(buffer, at, op, motion == Motion::BigWord, times, last),
        Motion::LineEnd => chars(at, line_end(buffer, (line + times - 1).min(last))),
        Motion::End | Motion::BigEnd | Motion::LastNonBlank => through(to()),
        Motion::Pair => through(vim_edit::pair(buffer, at)?),
        // Next to it already, `t` still takes the caret's own character.
        Motion::Find { to, forward, till, again } => {
            let to = vim_edit::found(buffer, at, to, forward, till, times, again && till && times == 1)?;
            if forward { through(to) } else { chars(at, to) }
        }
        Motion::Back | Motion::BigBack | Motion::BackEnd | Motion::BigBackEnd if at == 0 => return None,
        Motion::BackEnd | Motion::BigBackEnd => through(to()),
        Motion::Left | Motion::Back | Motion::BigBack | Motion::LineStart | Motion::FirstNonBlank => chars(at, to()),
        Motion::Paragraph { forward } => {
            let to = vim_edit::paragraph(buffer, line, last, forward, times)?;
            // The last paragraph: to the text's end, not only its last line's start.
            if forward && to == last && !buffer.line(last).is_empty() {
                let taken = chars(at, line_end(buffer, last));
                return Some(whole(buffer, taken, op));
            }
            chars(at, buffer.line_start(to))
        }
    };
    Some(match motion {
        Motion::End
        | Motion::BigEnd
        | Motion::BackEnd
        | Motion::BigBackEnd
        | Motion::LastNonBlank
        | Motion::LineEnd
        | Motion::Pair
        | Motion::Find { forward: true, .. } => whole(buffer, taken, op),
        _ => exclusive(buffer, taken, op),
    })
}

/// `w` under an operator: the last word's end, not the next line's first word; `cw` on a word is
/// `ce`, and stays on a word's last character.
fn word(buffer: &Buffer, at: usize, op: Op, big: bool, times: usize, last: usize) -> Region {
    let kind = |p: usize| vim_edit::kind_at(buffer, p, big);
    let end = line_end(buffer, last);
    let mut p = at;
    if op == Op::Change && at < line_end(buffer, buffer.line_of(at)) && kind(at) != 0 {
        let next = vim_edit::next(buffer, at);
        let alone = next >= line_end(buffer, buffer.line_of(at)) || kind(next) != kind(at);
        for _ in usize::from(alone)..times {
            let to =
                vim_edit::word_end(buffer.text(), p, if big { vim_edit::big_kind } else { vim_edit::kind }).min(end);
            if to == p {
                break;
            }
            p = to;
        }
        let p = vim_edit::normal_at(buffer, p);
        return Region { range: at..vim_edit::next(buffer, p).min(end), lines: false };
    }
    for _ in 1..times {
        p = vim_edit::next_word(buffer, p, big).map_or(end, |to| to.min(end));
    }
    // The last step stays on its line; from an empty one, to the next line's start.
    let here = line_end(buffer, buffer.line_of(p));
    let to = match p == here {
        true => buffer.line_start(buffer.line_of(p) + 1).min(end),
        false => vim_edit::next_word(buffer, p, big).filter(|to| *to < here).unwrap_or(here),
    };
    Region { range: at..to.max(at), lines: false }
}

/// An exclusive motion's `taken`: ending at a line's start, it ends with the line before; from an
/// indent, those lines whole.
fn exclusive(buffer: &Buffer, taken: Region, op: Op) -> Region {
    let Range { start, end } = taken.range;
    let (from, to) = (buffer.line_of(start), buffer.line_of(end));
    if to > from && end == buffer.line_start(to) {
        if start <= buffer.line_start(from) + indent(buffer, from) {
            return lines(buffer, from, to - 1);
        }
        return whole(buffer, Region { range: start..line_end(buffer, to - 1), lines: false }, op);
    }
    whole(buffer, taken, op)
}

/// A `d` over more than one line with nothing but blanks left of it: the lines whole.
fn whole(buffer: &Buffer, taken: Region, op: Op) -> Region {
    let Range { start, end } = taken.range;
    let (from, to) = (buffer.line_of(start), buffer.line_of(end));
    let rest = &buffer.text()[end..line_end(buffer, to)];
    let blank = rest.trim_matches([' ', '\t']).is_empty() && start <= buffer.line_start(from) + indent(buffer, from);
    if op == Op::Delete && to > from && blank { lines(buffer, from, to) } else { taken }
}

/// `region`'s text for `p`: whole lines end in a break, the last one's too.
pub fn taken(buffer: &Buffer, region: &Region) -> Register {
    let mut text = buffer.text().get(region.range.clone()).unwrap_or_default().to_string();
    if region.lines && !text.ends_with('\n') {
        text.push_str(caret::line_ending(buffer));
    }
    Register { text, lines: region.lines }
}

/// What `d` takes out for `region`: the last lines of a text with no final break go with the
/// break before them.
pub fn deletion(buffer: &Buffer, region: &Region) -> Range<usize> {
    let Range { start, end } = region.range;
    if region.lines && end == buffer.text().len() && !buffer.text().ends_with('\n') && start > 0 {
        return line_end(buffer, buffer.line_of(start) - 1)..end;
    }
    start..end
}

/// What `c` takes out for `region`: of whole lines, their text, the first's indent and the last's
/// break kept.
pub fn changed(buffer: &Buffer, region: &Region) -> Range<usize> {
    let Range { start, end } = region.range;
    if !region.lines {
        return start..end;
    }
    let first = buffer.line_of(start);
    let last = buffer.line_of(end.saturating_sub(1).max(start));
    start + indent(buffer, first)..line_end(buffer, last).max(start + indent(buffer, first))
}

/// How `register` goes in: over what, as what, and where Normal's caret is after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    pub over: Range<usize>,
    pub text: String,
    pub caret: usize,
}

/// `p`, or `P` (`before`), `count` times, at `at`; over Visual's `selected`, in its place.
/// `most`: as many times as keep the text that long.
pub fn put(
    buffer: &Buffer,
    register: &Register,
    at: usize,
    before: bool,
    count: Option<u32>,
    selected: Option<&Region>,
    most: usize,
) -> Option<Put> {
    // A text with no break left takes the register's, so `Gddp` keeps a CRLF.
    let (one, ending) = match buffer.lines() {
        1 if register.text.contains("\r\n") => (register.text.clone(), "\r\n"),
        _ => (caret::pasted(buffer, &register.text), caret::line_ending(buffer)),
    };
    if one.is_empty() {
        return None;
    }
    // What it replaces makes room; a break put beside it takes some.
    let gone = selected.map_or(0, |region| region.range.len());
    let extra = if selected.is_some_and(|region| region.lines != register.lines) { ending.len() } else { 0 };
    let room = most.saturating_sub(buffer.text().len() - gone + extra) / one.len();
    let mut text = one.repeat((count.unwrap_or(1).max(1) as usize).min(room));
    if text.is_empty() {
        return None;
    }
    let line = buffer.line_of(at).min(vim_edit::last_line(buffer));
    let unbroken = |text: &mut String| text.truncate(text.len() - if text.ends_with("\r\n") { 2 } else { 1 });
    if let Some(region) = selected {
        let over = region.range.clone();
        let mut lead = 0;
        match (register.lines, region.lines) {
            // Lines among characters: on lines of their own.
            (true, false) => {
                text.insert_str(0, ending);
                lead = ending.len();
            }
            // Characters for lines: a line.
            (false, true) if buffer.text()[over.clone()].ends_with('\n') => text.push_str(ending),
            (true, true) if !buffer.text()[over.clone()].ends_with('\n') => unbroken(&mut text),
            _ => {}
        }
        let caret = match register.lines || region.lines {
            true => over.start + lead + vim_edit::blanks(&text[lead..]),
            false => after_chars(&over, &text),
        };
        return Some(Put { over, text, caret });
    }
    if !register.lines {
        let here = if before || buffer.line(line).is_empty() { at } else { vim_edit::next(buffer, at) };
        let here = here.min(line_end(buffer, line));
        return Some(Put { caret: after_chars(&(here..here), &text), over: here..here, text });
    }
    let here = if before { buffer.line_start(line) } else { buffer.line_start(line + 1) };
    let mut lead = 0;
    // Under a last line with no break: the break goes first.
    if !before && !buffer.text().ends_with('\n') && here == buffer.text().len() {
        // The only line taken: the text's final break is the register's.
        if !buffer.text().is_empty() {
            unbroken(&mut text);
        }
        text.insert_str(0, ending);
        lead = ending.len();
    }
    Some(Put { over: here..here, caret: here + lead + vim_edit::blanks(&text[lead..]), text })
}

/// Characters put at `over`: the caret on the last, or on the first if they are of more than a line.
fn after_chars(over: &Range<usize>, text: &str) -> usize {
    match text.contains('\n') {
        true => over.start,
        false => over.start + text.grapheme_indices(true).next_back().map_or(0, |(i, _)| i),
    }
}
