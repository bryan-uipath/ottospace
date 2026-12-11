//! A permission request's value on one line, nothing hidden (`escaped`), and back (`unescaped`):
//! the runners write a request's fields with the one, the page reads an edit's input with the
//! other. Pure.

/// `value` on one line: `\` `\n` `\r` `\t` written out, other control characters, marks that hide
/// or reorder text (`capture::shows`) and line separators as `\u{…}`, the rest as is.
pub fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        let hidden = !crate::capture::shows(c) || matches!(c, '\u{2028}' | '\u{2029}');
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if hidden => out.extend(c.escape_unicode()),
            _ => out.push(c),
        }
    }
    out
}

/// `escaped`'s value again; `None` for text it never writes.
pub fn unescaped(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' if chars.next()? == '{' => {
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
            }
            _ => return None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_escaped_comes_back_as_it_was() {
        const PIECES: &[&str] = &[
            "\n",
            "\r",
            "\r\n",
            "\u{85}",
            "\u{2028}",
            "\u{2029}",
            "\u{202e}",
            "\u{200b}",
            "\u{1b}[2J",
            "\0",
            "\\",
            "\\n",
            "\\u{41}",
            "\t",
            "{",
            "}",
            "command: ls",
            "é",
            "👨‍👩‍👧",
            " ",
            "\"",
        ];
        let mut state = 7_u64;
        for _ in 0..2_000 {
            let mut next = |n: usize| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) as usize % n
            };
            let value: String = (0..next(8)).map(|_| PIECES[next(PIECES.len())]).collect();
            let line = escaped(&value);
            assert!(!line.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']), "{line:?}");
            assert_eq!(unescaped(&line).as_deref(), Some(value.as_str()), "{line:?}");
        }
        assert_eq!(unescaped("\\q"), None);
        assert_eq!(unescaped("trailing \\"), None);
    }
}
