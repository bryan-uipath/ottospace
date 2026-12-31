//! Places in a text as the protocol counts them, a line and a character in it, from and to our byte
//! offsets. A line ends at `\n`, `\r\n` or `\r`.

use std::ops::Range;

/// What a character counts: the server picks. UTF-16 is every server's; some offer UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16,
}

impl Encoding {
    fn units(self, text: &str) -> usize {
        match self {
            Encoding::Utf8 => text.len(),
            Encoding::Utf16 => text.chars().map(char::len_utf16).sum(),
        }
    }
}

/// Both from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub character: usize,
}

/// Where the line after the one at `from` starts; none on the last.
fn next_line(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let end = from + bytes[from..].iter().position(|b| matches!(b, b'\n' | b'\r'))?;
    Some(end + if bytes[end..].starts_with(b"\r\n") { 2 } else { 1 })
}

/// `at` is inside a character or a `\r\n`, which have no place in between.
fn within(text: &str, at: usize) -> bool {
    !text.is_char_boundary(at) || at > 0 && text.as_bytes()[at - 1..].starts_with(b"\r\n")
}

/// The place of `byte`, moved back to a character's start, or before a `\r\n`.
pub fn position(text: &str, byte: usize, encoding: Encoding) -> Position {
    let mut byte = byte.min(text.len());
    while within(text, byte) {
        byte -= 1;
    }
    let (mut line, mut start) = (0, 0);
    while let Some(next) = next_line(text, start).filter(|next| *next <= byte) {
        (line, start) = (line + 1, next);
    }
    Position { line, character: encoding.units(&text[start..byte]) }
}

/// The byte at `at`: past a line's end, its end; past the last line, the text's.
pub fn byte(text: &str, at: Position, encoding: Encoding) -> usize {
    let mut start = 0;
    for _ in 0..at.line {
        let Some(next) = next_line(text, start) else { return text.len() };
        start = next;
    }
    let line = text[start..].split(['\n', '\r']).next().unwrap_or_default();
    let mut left = at.character;
    for (offset, c) in line.char_indices() {
        let units = encoding.units(c.encode_utf8(&mut [0; 4]));
        if left < units {
            return start + offset;
        }
        left -= units;
    }
    start + line.len()
}

/// The one span of `old` that gives way, and what goes there, to make `new`. Never `within`.
pub fn change<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while within(old, start) || within(new, start) {
        start -= 1;
    }
    let room = old.len().min(new.len()) - start;
    let mut same = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    while within(old, old.len() - same) || within(new, new.len() - same) {
        same -= 1;
    }
    (start..old.len() - same, &new[start..new.len() - same])
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Encoding; 2] = [Encoding::Utf8, Encoding::Utf16];

    #[test]
    fn a_character_counts_as_its_encoding_says() {
        let text = "a\r\né😀b\rc\n";
        let b = text.find('b').unwrap();
        assert_eq!(position(text, b, Encoding::Utf16), Position { line: 1, character: 3 });
        assert_eq!(position(text, b, Encoding::Utf8), Position { line: 1, character: 6 });
        assert_eq!(position(text, text.find('c').unwrap(), Encoding::Utf16), Position { line: 2, character: 0 });
        assert_eq!(position(text, text.len(), Encoding::Utf16), Position { line: 3, character: 0 });
    }

    #[test]
    fn a_place_that_is_not_there_is_the_nearest_before() {
        let text = "ab\r\n😀\n";
        let at = |line, character| byte(text, Position { line, character }, Encoding::Utf16);
        assert_eq!(at(0, 99), 2, "the line's end, before its ending");
        assert_eq!(at(1, 1), 4, "half of the emoji: its start");
        assert_eq!(at(9, 0), text.len());
        assert_eq!(position(text, 3, Encoding::Utf16), Position { line: 0, character: 2 }, "inside its ending");
    }

    /// The server's side of a change: the range is put back from its two places.
    fn applied(old: &str, new: &str, encoding: Encoding) -> String {
        let (range, text) = change(old, new);
        let there = |at| byte(old, position(old, at, encoding), encoding);
        format!("{}{text}{}", &old[..there(range.start)], &old[there(range.end)..])
    }

    #[test]
    fn any_change_of_text_arrives_as_it_was_made() {
        // xorshift: the same texts each run.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut roll = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed % below as u64).unwrap()
        };
        // é and è, and the two emoji, share their first bytes.
        let parts = ["a", "b", "é", "è", "😀", "😁", "\n", "\r\n", "\r", ""];
        for step in 0..20_000 {
            let mut text = |most| (0..roll(most)).map(|_| parts[roll(parts.len())]).collect::<String>();
            let (head, tail, was, now) = (text(4), text(4), text(4), text(4));
            let (old, new) = (format!("{head}{was}{tail}"), format!("{head}{now}{tail}"));
            for encoding in BOTH {
                assert_eq!(applied(&old, &new, encoding), new, "step {step}: {old:?} to {new:?}, {encoding:?}");
            }
        }
    }

    #[test]
    fn a_letter_typed_sends_a_letter() {
        assert_eq!(change("let x = 1;\nlet y;", "let x = 12;\nlet y;"), (9..9, "2"));
        assert_eq!(change("aa", "aaa"), (2..2, "a"));
        assert_eq!(change("same", "same"), (4..4, ""));
    }
}
