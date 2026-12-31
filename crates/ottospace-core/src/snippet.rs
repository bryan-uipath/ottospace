//! A language server's snippet: text with places to fill in, e.g. `title="$1"`. Pure.

use std::ops::Range;

/// A place to fill in, and its turn: `$1` first, `$0` (`LAST`) last.
pub type Stop = (u32, Range<usize>);

/// `$0`'s turn.
const LAST: u32 = u32::MAX;

/// What `snippet` types, and its stops in the text's order, never one in another. One is always `LAST`: with no `$0`, a
/// last stop at the text's end, else that end. A number's second place is no stop; a variable is its default, or nothing.
pub fn parse(snippet: &str) -> (String, Vec<Stop>) {
    let snippet = snippet.replace("\r\n", "\n");
    let (mut text, mut stops) = (String::new(), Vec::<Stop>::new());
    // The `${…:` still open: a stop's number, and where its default starts.
    let mut open: Vec<(Option<u32>, usize)> = Vec::new();
    let mut rest = snippet.as_str();
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\\' if rest.starts_with(['$', '}', '\\']) => {
                text.push_str(&rest[..1]);
                rest = &rest[1..];
            }
            '}' if !open.is_empty() => {
                if let Some((Some(turn), start)) = open.pop().filter(|_| open.is_empty()) {
                    stops.push((turn, start..text.len()));
                }
            }
            '$' => {
                let braced = rest.starts_with('{');
                let named = &rest[usize::from(braced)..];
                let digits = named.len() - named.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let letters = named.trim_start_matches(|c: char| c == '_' || c.is_ascii_alphanumeric());
                let len = if digits > 0 { digits } else { named.len() - letters.len() };
                let turn = (digits > 0).then(|| match named[..digits].parse() {
                    Ok(0) => LAST,
                    turn => turn.unwrap_or(LAST - 1),
                });
                let (after, at) = (&named[len..], text.len());
                match after.chars().next() {
                    _ if len == 0 => {
                        text.push('$');
                        continue;
                    }
                    Some(':') if braced => {
                        open.push((turn, at));
                        rest = &after[1..];
                        continue;
                    }
                    // A choice: its first.
                    Some('|') if braced => {
                        let (choices, after) = after[1..].split_once("|}").unwrap_or((&after[1..], ""));
                        let mut choice = choices.chars();
                        while let Some(c) = choice.next().filter(|c| *c != ',') {
                            text.extend(if c == '\\' { choice.next() } else { Some(c) });
                        }
                        rest = after;
                    }
                    // `${1}`; a transform (`${1/a/b/}`) goes.
                    _ if braced => rest = after.split_once('}').map_or("", |(_, after)| after),
                    _ => rest = after,
                }
                if let Some(turn) = turn.filter(|_| open.is_empty()) {
                    stops.push((turn, at..text.len()));
                }
            }
            _ => text.push(c),
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    stops.retain(|(turn, _)| seen.insert(*turn));
    if !seen.contains(&LAST) {
        let end = text.len()..text.len();
        match stops.iter_mut().max_by_key(|(turn, _)| *turn).filter(|(_, at)| *at == end) {
            Some((turn, _)) => *turn = LAST,
            None => stops.push((LAST, end)),
        }
    }
    (text, stops)
}

/// `text` and its `stops` as they go in a file: each further line after `newline` (a break and the line's indent), and
/// its own indent, by tabs or 4 spaces, in `indent`s.
pub(crate) fn laid(text: &str, stops: &[Stop], newline: &str, indent: &str) -> (String, Vec<Stop>) {
    let mut out = String::new();
    // Of each line, where what follows its indent was and is.
    let (mut lines, mut start) = (Vec::new(), 0);
    for (n, line) in text.split('\n').enumerate() {
        let mut own = line;
        if n > 0 {
            out.push_str(newline);
            while let Some(less) = own.strip_prefix('\t').or_else(|| own.strip_prefix("    ")) {
                out.push_str(indent);
                own = less;
            }
        }
        lines.push((start, start + line.len() - own.len(), out.len()));
        out.push_str(own);
        start += line.len() + 1;
    }
    let to = |at: usize| {
        let (_, was, now) = lines[lines.partition_point(|(start, ..)| *start <= at) - 1];
        now + at.saturating_sub(was)
    };
    let stops = stops.iter().map(|(turn, at)| (*turn, to(at.start)..to(at.end))).collect();
    (out, stops)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippets_places_are_found_and_one_is_last() {
        let row = |text: &str, stops: &[Stop]| (text.to_string(), stops.to_vec());
        assert_eq!(parse("title=\"$1\""), row("title=\"\"", &[(1, 7..7), (LAST, 8..8)]));
        assert_eq!(parse("sail() {\n    $0\n}"), row("sail() {\n    \n}", &[(LAST, 13..13)]));
        assert_eq!(parse("case 1:$1\ncase 2:$2"), row("case 1:\ncase 2:", &[(1, 7..7), (LAST, 15..15)]));
        assert_eq!(parse("f(${2:é}, ${1:b})"), row("f(é, b)", &[(2, 2..4), (1, 6..7), (LAST, 8..8)]));
        assert_eq!(parse("plain"), row("plain", &[(LAST, 5..5)]));
    }

    #[test]
    fn what_is_no_place_is_text_or_goes() {
        let text = |snippet: &str| parse(snippet).0;
        assert_eq!(text(r"`\${a\}` \\ \n $ $."), r"`${a}` \ \n $ $.");
        assert_eq!(text("${1|o\\,ne,two|}$TM_FILE${NAME:x}${1/a/b/}}"), "o,nex}");
        // Within another, or its number again: no stop of its own.
        assert_eq!(parse("${1:a ${2:b} $3}$1"), ("a b ".into(), vec![(1, 0..4), (LAST, 4..4)]));
        // Cut short, a number too large, or deep: no panic.
        for odd in ["${", "$", "${1", "${1:", "${1|", "\\", "$99999999999999", "é$é"] {
            parse(odd);
        }
        parse(&"${1:".repeat(100_000));
    }

    #[test]
    fn it_takes_the_files_breaks_and_indent() {
        let (text, stops) = parse("sail() {\r\n    if {\r\n        $1\n    }\n}$0");
        let (text, stops) = laid(&text, &stops, "\r\n\t", "  ");
        assert_eq!(text, "sail() {\r\n\t  if {\r\n\t    \r\n\t  }\r\n\t}");
        let at: Vec<_> = stops.iter().map(|(_, at)| &text[..at.start]).collect();
        assert_eq!(at, ["sail() {\r\n\t  if {\r\n\t    ", text.as_str()]);
    }
}
