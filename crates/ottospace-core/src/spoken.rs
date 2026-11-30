//! Words said for a shell, as typed: "git commit dash m" → `git commit -m`, "cd tilde slash code"
//! → `cd ~/code` (`docs/ai/dictation.md` §4). Pure. What the recogniser adds for prose (commas,
//! a full stop, a capital) goes; a line break or a control character never comes out.

/// How a symbol meets its neighbours.
#[derive(Clone, Copy, PartialEq)]
enum Glue {
    /// Spaced like a word: `|`, `&&`.
    Apart,
    /// Joined to the word after it: `-`, `~`, `$`.
    Before,
    /// Joined on both sides: `/`, `.`, `=`.
    Both,
}

/// Spoken names, longest first so "dash dash" is not "dash" twice.
const SYMBOLS: [(&[&str], &str, Glue); 26] = [
    (&["dash", "dash"], "--", Glue::Before),
    (&["double", "dash"], "--", Glue::Before),
    (&["and", "and"], "&&", Glue::Apart),
    (&["dot", "dot"], "..", Glue::Before),
    (&["greater", "than"], ">", Glue::Apart),
    (&["less", "than"], "<", Glue::Apart),
    (&["at", "sign"], "@", Glue::Before),
    (&["dash"], "-", Glue::Before),
    (&["hyphen"], "-", Glue::Before),
    (&["minus"], "-", Glue::Before),
    (&["pipe"], "|", Glue::Apart),
    (&["slash"], "/", Glue::Both),
    (&["backslash"], "\\", Glue::Both),
    (&["tilde"], "~", Glue::Before),
    (&["dot"], ".", Glue::Both),
    (&["period"], ".", Glue::Both),
    (&["underscore"], "_", Glue::Both),
    (&["equals"], "=", Glue::Both),
    (&["colon"], ":", Glue::Both),
    (&["semicolon"], ";", Glue::Apart),
    (&["ampersand"], "&", Glue::Apart),
    (&["star"], "*", Glue::Before),
    (&["asterisk"], "*", Glue::Before),
    (&["dollar"], "$", Glue::Before),
    (&["hash"], "#", Glue::Before),
    (&["comma"], ",", Glue::Both),
];

/// A word as matched: lower case, the recogniser's punctuation off its ends.
fn bare(word: &str) -> String {
    word.trim_matches(|c: char| matches!(c, ',' | '.' | '?' | '!' | ';' | ':')).to_lowercase()
}

/// `words` as a shell line: spoken symbols typed, "quote … end quote" quoted, prose punctuation
/// off, one line of printable characters.
pub fn as_typed(words: &str) -> String {
    let words: Vec<&str> = words.split_whitespace().collect();
    let bares: Vec<String> = words.iter().map(|word| bare(word)).collect();
    let mut out = String::new();
    // Whether the next piece joins the last with no space.
    let mut glued = true;
    let mut quoting = false;
    // After "dollar": a variable's name, upper case, until a space ("dollar build underscore dir"
    // is `$BUILD_DIR`).
    let mut variable = false;
    // The line's command alone so far: a symbol joined on both sides starts its argument instead
    // ("ls slash tmp" is `ls /tmp`, "src slash main" is `src/main`).
    let mut command_only = false;
    let mut i = 0;
    let put = |out: &mut String, piece: &str, glue_before: bool, glued: bool, variable: &mut bool| {
        if !out.is_empty() && !glued && !glue_before {
            out.push(' ');
            *variable = false;
        }
        out.push_str(piece);
    };
    while i < words.len() {
        let rest = &bares[i..];
        if rest.starts_with(&["end".into(), "quote".into()]) && quoting {
            out.push('"');
            (quoting, glued, i) = (false, false, i + 2);
            continue;
        }
        if rest.first().is_some_and(|w| w == "quote") && !quoting {
            put(&mut out, "\"", false, glued, &mut variable);
            (quoting, glued, i) = (true, true, i + 1);
            continue;
        }
        let symbol =
            SYMBOLS.iter().find(|(said, ..)| rest.len() >= said.len() && said.iter().zip(rest).all(|(s, w)| s == w));
        if let Some((said, typed, glue)) = symbol {
            put(&mut out, typed, *glue == Glue::Both && !command_only, glued, &mut variable);
            (glued, command_only) = (*glue != Glue::Apart, false);
            variable |= *typed == "$";
            i += said.len();
            continue;
        }
        // A word: as said, its prose punctuation off its end (a leading `.` is a path's); the
        // first of a sentence-cased line lower.
        let word = words[i].trim_end_matches(|c: char| matches!(c, ',' | '.' | '?' | '!'));
        let first = out.is_empty();
        let word = if first && word.chars().skip(1).all(|c| !c.is_uppercase()) {
            word.to_lowercase()
        } else {
            word.to_string()
        };
        if !word.is_empty() {
            put(&mut out, &word, false, glued, &mut variable);
            let word = if variable { word.to_uppercase() } else { word };
            out.truncate(out.len() - word.len());
            out.push_str(&word);
            (glued, command_only) = (false, first);
        }
        i += 1;
    }
    if quoting {
        out.push('"');
    }
    one_line(&out)
}

/// One line of printable characters: line breaks and control characters out, as dictated words
/// must never press ↵ or a key of their own.
pub fn one_line(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_symbols_are_typed_and_join_as_a_shell_line_would() {
        let cases = [
            ("git commit dash m quote fix the login loop end quote", r#"git commit -m "fix the login loop""#),
            ("cd tilde slash code slash ottospace", "cd ~/code/ottospace"),
            ("Cargo test dash dash release", "cargo test --release"),
            ("ls dash la pipe grep src", "ls -la | grep src"),
            ("cat main dot rs", "cat main.rs"),
            ("make and and make install", "make && make install"),
            ("echo dollar home greater than out dot txt", "echo $HOME > out.txt"),
            ("rm dash rf dollar build underscore dir slash", "rm -rf $BUILD_DIR/"),
            ("ls slash tmp", "ls /tmp"),
            ("cat slash etc slash hosts", "cat /etc/hosts"),
            ("ls star dot rs", "ls *.rs"),
            ("rm star", "rm *"),
            ("cd slash", "cd /"),
            ("cat src slash main dot rs", "cat src/main.rs"),
            ("cd ../app", "cd ../app"),
            ("cat .env", "cat .env"),
            ("cat dot env", "cat .env"),
            ("Testing, 12, 3.", "testing 12 3"),
            ("cargo run dash p ottospace dash dash name equals foo", "cargo run -p ottospace --name=foo"),
            ("cd dot dot", "cd .."),
            ("echo quote hello", r#"echo "hello""#),
            ("", ""),
        ];
        for (said, typed) in cases {
            assert_eq!(as_typed(said), typed, "{said}");
        }
    }

    #[test]
    fn a_line_break_or_control_character_never_comes_out() {
        assert_eq!(one_line("rm -rf x\nrm -rf y\r\x1b[A\t"), "rm -rf x rm -rf y [A");
        assert_eq!(as_typed("ls\npwd"), "ls pwd");
    }
}
