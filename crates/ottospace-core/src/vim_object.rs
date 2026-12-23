//! Vim's text objects (`iw`, `a(`, `ip`): what each takes in a buffer, as vim's own search does.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::Buffer;
use crate::vim_edit::{self, last_line};
use crate::vim_op::{self, Region};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    /// `w`, and `W` (`big`).
    Word { big: bool },
    /// `(` `{` `[` `<`, by either end; `b`, `B`.
    Pair(u8, u8),
    /// `"`, `'` or a backtick: a string on the caret's line.
    Quote(u8),
    /// `p`.
    Paragraph,
}

impl Object {
    /// The object `key` names after `i` or `a`. Sentences and tags: none yet.
    pub fn of(key: &str) -> Option<Self> {
        Some(match key {
            "w" | "W" => Object::Word { big: key == "W" },
            "(" | ")" | "b" => Object::Pair(b'(', b')'),
            "{" | "}" | "B" => Object::Pair(b'{', b'}'),
            "[" | "]" => Object::Pair(b'[', b']'),
            "<" | ">" => Object::Pair(b'<', b'>'),
            "\"" | "'" | "`" => Object::Quote(key.as_bytes()[0]),
            "p" => Object::Paragraph,
            _ => return None,
        })
    }
}

/// What `object` is at `head`: with what is round it if `around` (`aw`, `a(`), else inside (`iw`).
/// `anchor`: Visual's other end, whose selection grows (`lines`: of whole lines).
/// `None`: no such object there.
pub fn object(
    buffer: &Buffer,
    anchor: Option<usize>,
    lines: bool,
    head: usize,
    object: Object,
    around: bool,
    count: Option<u32>,
) -> Option<Taken> {
    let last = last_line(buffer);
    if buffer.line_of(head) > last {
        return None;
    }
    let times = count.unwrap_or(1).max(1) as usize;
    let text = Text { buffer, last };
    let grown = anchor.filter(|anchor| *anchor != head);
    let mut taken = match object {
        // Grown backwards: not yet.
        Object::Word { .. } | Object::Paragraph if grown.is_some_and(|anchor| anchor > head) => None,
        Object::Word { big } => text.word(grown, head, big, around, times),
        Object::Pair(open, close) => text.pair(grown, head, (open, close), around, times),
        Object::Quote(quote) => match grown {
            Some(anchor) => text.quote_grown(anchor, head, quote, around, times),
            // `vi"` on `""`: the quotes, as there is no character to select.
            None => text
                .quote(head, quote, around, times)
                .filter(|taken| anchor.is_none() || !taken.region.range.is_empty())
                .or_else(|| text.quote(head, quote, around, 2)),
        },
        Object::Paragraph => {
            let [from, to] = text.paragraph(grown, buffer.line_of(head), lines, around, times)?;
            Some(Taken { region: vim_op::lines(buffer, from, to), exclusive: false })
        }
    }?;
    // On whole graphemes: an accent on a quote is the quote's, not inside it.
    let Range { start, end } = taken.region.range;
    taken.region.range = match around {
        true => buffer.snap(start)..buffer.snap_up(end),
        false => buffer.snap_up(start)..buffer.snap(end).max(buffer.snap_up(start)),
    };
    Some(taken)
}

/// An object's text. `exclusive`: it ends at a line's start, so an operator takes the lines before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub region: Region,
    pub exclusive: bool,
}

fn chars(range: Range<usize>, exclusive: bool) -> Option<Taken> {
    Some(Taken { region: Region { range, lines: false }, exclusive })
}

/// Vim's walk over a text: a place is a character, or the end of a line (a blank).
struct Text<'a> {
    buffer: &'a Buffer,
    last: usize,
}

/// Where a step landed.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// On a character.
    On,
    /// On a line's end.
    End,
    /// At the next line's start, or back at the end of the line before.
    Line,
    /// Nowhere: the text's edge.
    Edge,
}

impl Text<'_> {
    fn line(&self, p: usize) -> usize {
        self.buffer.line_of(p)
    }

    fn start(&self, p: usize) -> usize {
        self.buffer.line_start(self.line(p))
    }

    fn end(&self, p: usize) -> usize {
        vim_op::line_end(self.buffer, self.line(p))
    }

    /// 0: a blank or a line's end.
    fn kind(&self, p: usize, big: bool) -> u8 {
        if p >= self.end(p) { 0 } else { vim_edit::kind_at(self.buffer, p, big) }
    }

    fn inc(&self, p: &mut usize) -> Step {
        let end = self.end(*p);
        if *p < end {
            *p = vim_edit::next(self.buffer, *p).min(end);
            return if *p == end { Step::End } else { Step::On };
        }
        if self.line(*p) >= self.last {
            return Step::Edge;
        }
        *p = self.buffer.line_start(self.line(*p) + 1);
        Step::Line
    }

    fn dec(&self, p: &mut usize) -> Step {
        let start = self.start(*p);
        if let Some((i, _)) = self.buffer.text()[start..*p].grapheme_indices(true).next_back() {
            *p = start + i;
            return Step::On;
        }
        if start == 0 {
            return Step::Edge;
        }
        *p = self.end(start - 1);
        Step::Line
    }

    /// `inc`, over a line's end to the next line.
    fn incl(&self, p: &mut usize) -> Step {
        match self.inc(p) {
            Step::End => self.inc(p),
            step => step,
        }
    }

    /// `dec`, over a line's end to its last character.
    fn decl(&self, p: &mut usize) -> Step {
        match self.dec(p) {
            Step::Line if *p > self.start(*p) => self.dec(p),
            step => step,
        }
    }

    /// Past the word at `p` and the blanks after it, to its line's end at most.
    fn past_word(&self, p: &mut usize, big: bool) -> bool {
        let kind = self.kind(*p, big);
        let last = self.line(*p) == self.last;
        match self.inc(p) {
            Step::Edge => return false,
            Step::On => {}
            _ => return !last,
        }
        if kind != 0 {
            while self.kind(*p, big) == kind {
                if self.inc(p) != Step::On {
                    return true;
                }
            }
        }
        while self.kind(*p, big) == 0 {
            if *p == self.start(*p) && *p == self.end(*p) {
                break;
            }
            match self.inc(p) {
                Step::On => {}
                _ => break,
            }
        }
        true
    }

    /// To the end of the word at `p`, or after the blanks there; an empty line is one.
    fn word_end(&self, p: &mut usize, big: bool) -> bool {
        let kind = self.kind(*p, big);
        if self.inc(p) == Step::Edge {
            return false;
        }
        if kind == 0 {
            while self.kind(*p, big) == 0 {
                if *p == self.start(*p) && *p == self.end(*p) {
                    return true;
                }
                if self.inc(p) == Step::Edge {
                    return false;
                }
            }
        }
        let kind = if kind == 0 { self.kind(*p, big) } else { kind };
        while self.kind(*p, big) == kind {
            if self.inc(p) == Step::Edge {
                break;
            }
        }
        self.dec(p);
        true
    }

    /// Back to where the word or the blanks at `p` start in its line.
    fn run_start(&self, p: &mut usize, big: bool) {
        let (kind, start) = (self.kind(*p, big), self.start(*p));
        let before = self.buffer.text()[start..*p].grapheme_indices(true).rev();
        let run = before.take_while(|(i, _)| self.kind(start + i, big) == kind);
        *p = run.last().map_or(*p, |(i, _)| start + i);
    }

    fn word(&self, grown: Option<usize>, head: usize, big: bool, around: bool, times: usize) -> Option<Taken> {
        let (mut p, mut left) = (head, times);
        let (mut start, mut white, mut inclusive) = (grown.unwrap_or(head), false, true);
        if grown.is_none() {
            self.run_start(&mut p, big);
            start = p;
            if (self.kind(p, big) == 0) == around {
                if !self.word_end(&mut p, big) {
                    return None;
                }
            } else {
                self.past_word(&mut p, big);
                if p == self.start(p) {
                    self.decl(&mut p)
                } else {
                    self.dec(&mut p)
                };
                white = around;
            }
            left -= 1;
        }
        for _ in 0..left {
            inclusive = true;
            if self.incl(&mut p) == Step::Edge {
                return None;
            }
            // The blanks alone, or a word; `aw` has both, in the order it began.
            if around == (self.kind(p, big) == 0) {
                if !self.word_end(&mut p, big) {
                    return None;
                }
            } else {
                self.past_word(&mut p, big);
                if p == self.start(p) {
                    inclusive = false;
                } else {
                    self.dec(&mut p);
                }
            }
        }
        // No blanks after it: those before it, but not an indent.
        if white && (self.kind(p, big) != 0 || !inclusive) {
            let mut before = start;
            if before > self.start(before) {
                self.dec(&mut before);
                self.run_start(&mut before, big);
                if self.kind(before, big) == 0 && before > self.start(before) {
                    start = before;
                }
            }
        }
        let end = if inclusive && p < self.end(p) { vim_edit::next(self.buffer, p) } else { p };
        chars(start..end, !inclusive)
    }

    /// The bracket `open` still open before `p`; brackets in strings count, as for `%`.
    fn opened(&self, p: usize, (open, close): (u8, u8)) -> Option<usize> {
        let mut deep = 0usize;
        self.buffer.text().as_bytes()[..p].iter().rposition(|c| {
            match *c {
                c if c == close => deep += 1,
                c if c == open && deep == 0 => return true,
                c if c == open => deep -= 1,
                _ => {}
            }
            false
        })
    }

    /// In none: the next that opens from `p` on, or (`2i(`) the first that many deep.
    fn opens(&self, p: usize, (open, close): (u8, u8), times: usize) -> Option<usize> {
        let mut deep = 0usize;
        let found = self.buffer.text().as_bytes()[p..].iter().position(|c| {
            match *c {
                c if c == open => deep += 1,
                c if c == close => deep = deep.saturating_sub(1),
                _ => {}
            }
            deep == times
        });
        found.map(|i| p + i)
    }

    /// Where the one open at `p` closes.
    fn closed(&self, p: usize, (open, close): (u8, u8)) -> Option<usize> {
        let mut deep = 0usize;
        let found = self.buffer.text().as_bytes()[p..].iter().position(|c| {
            match *c {
                c if c == open => deep += 1,
                c if c == close => deep -= 1,
                _ => {}
            }
            deep == 0
        });
        found.map(|i| p + i)
    }

    /// `p` is one of the blanks its line starts with.
    fn in_indent(&self, p: usize) -> bool {
        p - self.start(p) < vim_edit::blanks(self.buffer.line(self.line(p)))
    }

    fn pair(&self, grown: Option<usize>, head: usize, ends: (u8, u8), around: bool, times: usize) -> Option<Taken> {
        let bytes = self.buffer.text().as_bytes();
        let mut p = grown.map_or(head, |anchor| anchor.min(head));
        if grown.is_none() {
            if ends.0 == b'{' && self.in_indent(p) {
                p = self.start(p) + vim_edit::blanks(self.buffer.line(self.line(p)));
            }
            if bytes.get(p) == Some(&ends.0) {
                p += 1;
            }
        }
        let was = grown.map(|anchor| anchor.min(head)..anchor.max(head));
        match self.opened(p, ends) {
            Some(open) => {
                p = open;
                for _ in 1..times {
                    p = self.opened(p, ends)?;
                }
            }
            None => p = self.opens(p, ends, times)?,
        }
        loop {
            let (mut start, mut end) = (p, self.closed(p, ends)?);
            if around {
                if was.as_ref().is_some_and(|was| start >= was.start && end <= was.end) {
                    p = self.opened(p, ends)?;
                    continue;
                }
                return chars(start..end + 1, false);
            }
            self.incl(&mut start);
            let mut line = end == self.start(end);
            self.decl(&mut end);
            // A close on a line of its own: the lines before it.
            while self.in_indent(end) {
                (line, end) = (true, self.start(end));
                if self.decl(&mut end) != Step::On {
                    break;
                }
            }
            // Visual has it all already: the one round it.
            if was.as_ref().is_some_and(|was| start >= was.start && end <= was.end && start != end) {
                p = self.opened(p, ends)?;
                continue;
            }
            if line {
                self.incl(&mut end);
                return chars(start..end.max(start), true);
            }
            let end = if start <= end { vim_edit::next(self.buffer, end) } else { start };
            return chars(start..end, false);
        }
    }

    /// A string where Visual has a selection: `i"` again takes its quotes, `a"` again the next string.
    fn quote_grown(&self, anchor: usize, head: usize, quote: u8, around: bool, times: usize) -> Option<Taken> {
        let (from, to) = (anchor.min(head), vim_edit::next(self.buffer, anchor.max(head)));
        let bytes = self.buffer.text().as_bytes();
        let quotes = bytes[from..to].iter().filter(|c| **c == quote).count();
        let within = from > 0 && bytes[from - 1] == quote && bytes.get(to) == Some(&quote);
        match (quotes, around) {
            (0, false) if within => chars(from - 1..to + 1, false),
            (0, _) => self.quote(head, quote, around, times),
            // Whole strings already: on from them.
            (n, true) if n % 2 == 0 && anchor < head => {
                let rest = bytes[to..self.end(head)].iter().position(|c| *c == quote)?;
                let next = self.quote(to + rest, quote, true, 1)?.region.range;
                chars(from..next.end.max(to), false)
            }
            _ => None,
        }
    }

    fn quote(&self, head: usize, quote: u8, around: bool, times: usize) -> Option<Taken> {
        let from = self.start(head);
        let line = &self.buffer.text().as_bytes()[from..self.end(head)];
        let at = head - from;
        // The next quote from `i` on; `escapes`: past one after a backslash.
        let next = |mut i: usize, escapes: bool| {
            while i < line.len() {
                match line[i] {
                    b'\\' if escapes => i += 1,
                    c if c == quote => return Some(i),
                    _ => {}
                }
                i += 1;
            }
            None
        };
        let (mut start, mut end);
        if line.get(at) == Some(&quote) {
            // On one: which end it is, by the pairs from the line's start.
            (start, end) = (0, 0);
            while start == end || end < at {
                start = next(if end == 0 { 0 } else { end + 1 }, false).filter(|start| *start <= at)?;
                end = next(start + 1, true)?;
            }
        } else {
            let escaped = |i: usize| line[..i].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1;
            start = (0..at).rev().find(|i| line[*i] == quote && !escaped(*i)).or_else(|| next(at, false))?;
            end = next(start + 1, true)?;
        }
        let blank = |c: Option<&u8>| matches!(c, Some(b' ' | b'\t'));
        if around {
            match blank(line.get(end + 1)) {
                true => end += line[end + 1..].iter().take_while(|c| blank(Some(c))).count(),
                false => start -= line[..start].iter().rev().take_while(|c| blank(Some(c))).count(),
            }
        }
        // `2i"`: with its quotes, not the blanks.
        match around || times > 1 {
            true => chars(from + start..from + end + 1, false),
            false => chars(from + start + 1..from + end, false),
        }
    }

    fn paragraph(
        &self,
        grown: Option<usize>,
        line: usize,
        lines: bool,
        around: bool,
        times: usize,
    ) -> Option<[usize; 2]> {
        let last = self.last;
        let blank = |n: usize| vim_edit::blanks(self.buffer.line(n)) == self.buffer.line(n).len();
        // A form feed starts one.
        let edge = |n: usize| blank(n) || self.buffer.line(n).starts_with('\u{c}');
        let more = |from: usize| {
            let mut to = line;
            for _ in 0..times {
                if to == last {
                    return None;
                }
                for _ in 0..if around { 2 } else { 1 } {
                    if to == last {
                        break;
                    }
                    to += 1;
                    let white = blank(to);
                    while to < last && blank(to + 1) == white && (white || !edge(to + 1)) {
                        to += 1;
                    }
                }
            }
            Some([from, to])
        };
        if let Some(from) = grown.map(|anchor| self.line(anchor)).filter(|from| *from != line) {
            return more(from);
        }
        let (mut from, front) = (line, blank(line));
        while from > 0 && if front { blank(from - 1) } else { !blank(from - 1) && !edge(from) } {
            from -= 1;
        }
        // `to`: past the last line taken.
        let mut to = from;
        while to <= last && blank(to) {
            to += 1;
        }
        let times = if !around && front { times - 1 } else { times };
        for n in (0..times).rev() {
            if to > last {
                return None;
            }
            let white = blank(to);
            if around || !white {
                to += 1;
                while to <= last && !edge(to) {
                    to += 1;
                }
            }
            if n == 0 && front && around {
                break;
            }
            if around || white {
                while to <= last && blank(to) {
                    to += 1;
                }
            }
        }
        if around && !front && !blank(to - 1) {
            while from > 0 && blank(from - 1) {
                from -= 1;
            }
        }
        // Selected already (`vipip`): on to the next.
        if lines && [from, to - 1] == [line, line] {
            return more(from);
        }
        Some([from, to - 1])
    }
}
