//! Vim's small changes (`r`, `~`, `J`, ⌃A, ⌃X, `>`, `<`) as pure edits of a `Buffer`: the model applies them.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::Buffer;
use crate::caret;
use crate::vim_edit::{blanks, last_line};
use crate::vim_op::{Op, line_end};

/// `r` and its character, `~`, `J`; ⌃A, ⌃X (`less`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Small {
    Replace(char),
    Toggle,
    Join,
    Add { less: bool },
}

/// Edits of one step, in the text's order, and where the caret is after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub edits: Vec<(Range<usize>, String)>,
    pub caret: usize,
}

impl Changes {
    /// The bytes they add and take.
    pub fn sizes(&self) -> (usize, usize) {
        self.edits.iter().fold((0, 0), |(new, old), (over, text)| (new + text.len(), old + over.len()))
    }
}

/// `small` with the caret at `at`, `count` times, or over Visual's `selected`. `None`: not here.
pub fn small(buffer: &Buffer, at: usize, small: Small, count: u32, selected: Option<Range<usize>>) -> Option<Changes> {
    let count = count.max(1) as usize;
    match (small, selected) {
        (Small::Join, Some(over)) => {
            let [from, to] = caret::Caret::span(over.start, over.end, None).lines(buffer);
            join(buffer, from as usize, (to - from + 1).max(2) as usize)
        }
        (Small::Join, None) => join(buffer, buffer.line_of(at), count.max(2)),
        // A line broken there: one break, however many characters go.
        (Small::Replace('\n'), None) => {
            let (mut over, _) = ahead(buffer, at, count, true)?;
            let text = caret::newline(buffer, at);
            // The blanks after it go, as the new line has its indent.
            over.end += blanks(&buffer.text()[over.end..line_end(buffer, buffer.line_of(at))]);
            Some(Changes { caret: at + text.len(), edits: vec![(over, text)] })
        }
        (Small::Replace('\n'), Some(_)) => None,
        (Small::Replace(to), None) => {
            let (over, _) = ahead(buffer, at, count, true)?;
            Some(Changes { caret: at + to.len_utf8() * (count - 1), edits: vec![(over, to.to_string().repeat(count))] })
        }
        // Visual's is an operator (`Op::Swap`).
        (Small::Toggle, _) => {
            let (over, text) = ahead(buffer, at, count, false)?;
            let text: String = text.chars().map(toggled).collect();
            Some(Changes { caret: at + text.len(), edits: vec![(over, text)] })
        }
        // The number there, or the line's next; the caret on its last digit.
        (Small::Add { less }, None) => {
            let line = buffer.line_of(at);
            add(buffer, buffer.line_start(line)..line_end(buffer, line), at, count, less)
        }
        // Each line's first within the selection.
        (Small::Add { less }, Some(over)) => {
            let mut edits = Vec::new();
            for line in buffer.line_of(over.start)..=buffer.line_of(over.end) {
                let part = over.start.max(buffer.line_start(line))..over.end.min(line_end(buffer, line));
                let from = part.start;
                edits.extend(add(buffer, part, from, count, less).into_iter().flat_map(|changes| changes.edits));
            }
            (!edits.is_empty()).then_some(Changes { edits, caret: over.start })
        }
        // Line by line, the breaks kept.
        (Small::Replace(to), Some(over)) => {
            let mut edits = Vec::new();
            for line in buffer.line_of(over.start)..=buffer.line_of(over.end) {
                let part = over.start.max(buffer.line_start(line))..over.end.min(line_end(buffer, line));
                if part.start < part.end {
                    let was = &buffer.text()[part.clone()];
                    let text = to.to_string().repeat(was.graphemes(true).count());
                    edits.push((part, text));
                }
            }
            (!edits.is_empty()).then_some(Changes { edits, caret: over.start })
        }
    }
}

/// `over` in `op`'s case, line by line, what has it already left alone; the caret stays with `at`.
pub fn case(buffer: &Buffer, over: Range<usize>, op: Op, at: usize) -> Changes {
    let mut changes = Changes { edits: Vec::new(), caret: at };
    for line in buffer.line_of(over.start)..=buffer.line_of(over.end) {
        let part = over.start.max(buffer.line_start(line))..over.end.min(line_end(buffer, line));
        let was = buffer.text().get(part.clone()).unwrap_or_default();
        let cased = |c: char| match op {
            Op::Lower => only(c.to_lowercase()).unwrap_or(c),
            Op::Upper => only(c.to_uppercase()).unwrap_or(c),
            _ => toggled(c),
        };
        let now: String = was.chars().map(cased).collect();
        if now != was {
            // A letter's other case may be of more bytes, or fewer.
            if part.start < at {
                let before = at.min(part.end) - part.start;
                let after: usize = was[..before].chars().map(|c| cased(c).len_utf8()).sum();
                changes.caret = changes.caret + after - before;
            }
            changes.edits.push((part, now));
        }
    }
    changes
}

/// `count` characters from `at` on its line; fewer are left: those, or none if it needs `all`.
fn ahead(buffer: &Buffer, at: usize, count: usize, all: bool) -> Option<(Range<usize>, &str)> {
    let rest = &buffer.text()[at..line_end(buffer, buffer.line_of(at)).max(at)];
    let (mut taken, mut end) = (0, 0);
    for (i, g) in rest.grapheme_indices(true).take(count) {
        (taken, end) = (taken + 1, i + g.len());
    }
    (taken > 0 && (taken == count || !all)).then(|| (at..at + end, &rest[..end]))
}

/// `by` added to the first number of `within` that ends past `from`, or taken (`less`); the caret on its last digit.
pub fn add(buffer: &Buffer, within: Range<usize>, from: usize, by: usize, less: bool) -> Option<Changes> {
    let (over, text) = added(buffer.text().get(within.clone())?, from.saturating_sub(within.start), by, less)?;
    let over = within.start + over.start..within.start + over.end;
    // Whole characters, as the buffer edits them, what else is in them kept (`5️⃣`: `6️⃣`).
    let wide = buffer.snap(over.start)..buffer.snap_up(over.end);
    let [before, after] = [wide.start..over.start, over.end..wide.end].map(|part| &buffer.text()[part]);
    let caret = over.start + text.len() - 1;
    Some(Changes { edits: vec![(wide, format!("{before}{text}{after}"))], caret })
}

/// The first number of `text` that ends past `from`, and its radix: `-12`, `0x1F`, `0b101`.
fn number(text: &str, from: usize) -> Option<(Range<usize>, u32)> {
    let bytes = text.as_bytes();
    let run = |at: usize, radix| at + bytes[at..].iter().take_while(|c| char::from(**c).is_digit(radix)).count();
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let radix = match bytes.get(at..at + 2) {
            Some(b"0x" | b"0X") => 16,
            Some(b"0b" | b"0B") => 2,
            _ => 10,
        };
        let (number, radix) = match radix {
            16 | 2 if run(at + 2, radix) > at + 2 => (at..run(at + 2, radix), radix),
            // As in vim, any `-` before it is its sign (`x-1`).
            _ => (at - usize::from(at > 0 && bytes[at - 1] == b'-')..run(at, 10), 10),
        };
        // `0b102`: on its `2` too, `0b10` is the number, as in vim.
        let end = number.end.max(run(number.end, 10));
        if end > from {
            return Some((number, radix));
        }
        // `10x1f`: past its `10`, `0x1f` is the number, as in vim.
        let prefix = bytes[end - 1] == b'0' && matches!(bytes.get(end), Some(b'x' | b'X' | b'b' | b'B'));
        at = if prefix && end - 1 > at { end - 1 } else { end };
    }
    None
}

/// That number with `by` added, or taken (`less`), its leading zeros kept (`007`: `008`). `None`: none, or too large.
/// Past 64 bits a decimal goes on counting; vim's turns its sign or is cut.
fn added(text: &str, from: usize, by: usize, less: bool) -> Option<(Range<usize>, String)> {
    let (over, radix) = number(text, from)?;
    let was = &text[over.clone()];
    let by = if less { -(by as i64) } else { by as i64 };
    if radix == 10 {
        let now = was.parse::<i128>().ok()?.checked_add(by.into())?;
        let digits = was.trim_start_matches('-');
        let width = if digits.starts_with('0') { digits.len() } else { 0 };
        return Some((over, format!("{}{:0>width$}", if now < 0 { "-" } else { "" }, now.unsigned_abs())));
    }
    // 64 bits, round past either end, as vim's.
    let (prefix, digits) = was.split_at(2);
    let now = u64::from_str_radix(digits, radix).ok()?.wrapping_add_signed(by);
    // In the case of its last letter, else its `X`'s.
    let upper = was.chars().rfind(char::is_ascii_alphabetic).is_some_and(|c| c.is_ascii_uppercase());
    let now = match radix {
        2 => format!("{now:b}"),
        _ if upper => format!("{now:X}"),
        _ => format!("{now:x}"),
    };
    Some((over, format!("{prefix}{now:0>width$}", width = digits.len())))
}

/// `c` in its other case, where that is one character too.
fn toggled(c: char) -> char {
    if c.is_uppercase() { only(c.to_lowercase()) } else { only(c.to_uppercase()) }.unwrap_or(c)
}

fn only(mut to: impl Iterator<Item = char>) -> Option<char> {
    to.next().filter(|_| to.next().is_none())
}

/// `count` lines from `line` on as one: each break and the indent after it a space, but for none
/// before a `)` or an empty line, or after a blank.
fn join(buffer: &Buffer, line: usize, count: usize) -> Option<Changes> {
    let last = last_line(buffer);
    if line >= last {
        return None;
    }
    let to = (line + count - 1).min(last);
    let mut changes = Changes { edits: Vec::new(), caret: line_end(buffer, line) };
    let (mut before, mut any) = (buffer.line(line), !buffer.line(line).is_empty());
    for next in line + 1..=to {
        let text = &buffer.line(next)[blanks(buffer.line(next))..];
        let space = !text.is_empty() && !text.starts_with(')') && any && !before.ends_with([' ', '\t']);
        if next > line + 1 {
            changes.caret += before.len();
        }
        let from = line_end(buffer, next - 1);
        let caret = changes.caret;
        changes.edits.push((from..buffer.line_start(next) + blanks(buffer.line(next)), " ".repeat(space.into())));
        changes.caret = if next == to { caret } else { caret + usize::from(space) };
        any |= space || !text.is_empty();
        before = text;
    }
    Some(changes)
}

/// Lines `from` to `to` an indent further right, or left, `times` times; an empty one is left. No
/// edits if the text would be over `most` bytes.
pub fn shift(buffer: &Buffer, from: usize, to: usize, right: bool, times: usize, most: usize) -> Changes {
    let unit = caret::indent(buffer);
    // A tab counts as one indent; spaces, as many as the file's.
    let width = if unit == "\t" { 4 } else { unit.len() };
    let first = buffer.line_start(from) + blanks(buffer.line(from));
    let grown = (from..=to).filter(|line| right && !buffer.line(*line).is_empty()).count() * unit.len() * times;
    if grown > most.saturating_sub(buffer.text().len()) {
        return Changes { edits: Vec::new(), caret: first };
    }
    let (mut edits, indent) = (Vec::new(), if right { unit.repeat(times) } else { String::new() });
    for line in from..=to {
        let (start, text) = (buffer.line_start(line), buffer.line(line));
        if right && !text.is_empty() {
            edits.push((start..start, indent.clone()));
        }
        let (mut gone, all) = (0, blanks(text));
        for _ in 0..if right { 0 } else { times } {
            let rest = &text[gone..];
            let spaces = rest.bytes().take(width).take_while(|c| *c == b' ').count();
            gone += if rest.starts_with('\t') { 1 } else { spaces };
            if gone == all {
                break;
            }
        }
        if gone > 0 {
            edits.push((start..start + gone, String::new()));
        }
    }
    let grown = edits.first().filter(|(over, _)| over.start == buffer.line_start(from));
    let grown = grown.map_or((0, 0), |(over, text)| (text.len(), over.len()));
    Changes { edits, caret: first + grown.0 - grown.1 }
}
