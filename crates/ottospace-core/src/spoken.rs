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
            if variable {
                out.truncate(out.len() - word.len());
                out.push_str(&word.to_uppercase());
            }
            (glued, command_only) = (false, first);
        }
        i += 1;
    }
    if quoting {
        out.push('"');
    }
    one_line(&out)
}

/// git's subcommands that only read, said bare or with a flag of `GIT_FLAGS`.
const GIT: [&str; 5] = ["status", "log", "diff", "show", "branch"];
const GIT_FLAGS: [&str; 6] = ["-s", "-v", "--oneline", "--stat", "--staged", "--cached"];
/// Said after `ls` or `cd`, a request, not a folder's name: "cd back"; so is an adverb, "ls recursively".
const REQUESTS: [&str; 24] = [
    "back",
    "up",
    "home",
    "down",
    "out",
    "in",
    "into",
    "inside",
    "to",
    "here",
    "there",
    "again",
    "everything",
    "all",
    "it",
    "this",
    "that",
    "them",
    "files",
    "folders",
    "hidden",
    "details",
    "parent",
    "root",
];

/// `words` when they are a plain command said as itself, as the recogniser hears one: "LS" and
/// "L. S." are `ls`, "Get status." is `git status`, "LS dash LA" is `ls -la`. Typed with no card, so
/// only these forms, all harmless run as they are: `ls` and `cd` with one name or path, `pwd`,
/// `clear`, a git that reads. Else none: "list all files", "git diff dash dash output equals x".
pub fn plain(words: &str) -> Option<String> {
    let mut words = as_typed(words).split(' ').map(String::from).collect::<Vec<_>>();
    // Letters spelled out at the start: "C D src", "P. W. D.".
    let spelled = words.iter().take_while(|word| bare(word).chars().count() == 1).count();
    if spelled > 1 {
        let command = words.drain(..spelled).map(|letter| bare(&letter)).collect();
        words.insert(0, command);
    }
    // Flags in lower case, as the rest: capitals are the recogniser's.
    for word in words.iter_mut().filter(|word| word.starts_with('-')) {
        *word = word.to_lowercase();
    }
    let (command, rest) = words.split_first()?;
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let git = rest.first().map(|sub| sub.to_lowercase()).filter(|sub| GIT.contains(&sub.as_str()));
    // Misheard, only where nothing else fits (Parakeet, of `say`'s voices).
    let command = match command.to_lowercase().as_str() {
        "ellis" | "else" | "els" | "l's" if rest.is_empty() => "ls".to_string(),
        "get" | "jit" if git.is_some() => "git".to_string(),
        command => command.to_string(),
    };
    // One name or path, of no character a shell expands but `~` and `*`.
    let place = |word: &str| {
        !word.starts_with('-')
            && word.chars().all(|c| c.is_alphanumeric() || "_-./~*".contains(c))
            && !REQUESTS.contains(&word.to_lowercase().as_str())
            && !word.to_lowercase().ends_with("ly")
    };
    let ls_flag =
        |word: &str| word.strip_prefix('-').is_some_and(|f| !f.is_empty() && f.chars().all(|c| "alhtr1".contains(c)));
    let typed = |args: &[&str]| Some([&[command.as_str()], args].concat().join(" "));
    match (command.as_str(), rest.as_slice()) {
        ("pwd" | "clear" | "ls" | "cd", []) | ("cd", ["-"]) => typed(&rest),
        ("ls" | "cd", [at]) if place(at) => typed(&rest),
        ("ls", [flag]) if ls_flag(flag) => typed(&rest),
        ("ls", [flag, at]) if ls_flag(flag) && place(at) => typed(&rest),
        ("git", [_, flags @ ..]) if flags.iter().all(|flag| GIT_FLAGS.contains(flag)) => {
            let sub = git?;
            typed(&[&[sub.as_str()], flags].concat())
        }
        _ => None,
    }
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
    fn a_plain_command_is_known_as_the_recogniser_hears_it_and_a_request_is_not() {
        let cases = [
            ("LS", "ls"),
            ("Ls.", "ls"),
            ("L. S.", "ls"),
            ("L S", "ls"),
            ("Ellis", "ls"),
            ("L's.", "ls"),
            ("Els.", "ls"),
            ("Else.", "ls"),
            ("C D", "cd"),
            ("C D dot dot", "cd .."),
            ("cd tilde slash code", "cd ~/code"),
            ("cd src", "cd src"),
            ("PWD.", "pwd"),
            ("P. W. D.", "pwd"),
            ("Clear.", "clear"),
            ("ls dash la", "ls -la"),
            ("Git status", "git status"),
            ("Get Status.", "git status"),
            ("JIT diff", "git diff"),
            ("git log dash dash oneline", "git log --oneline"),
            ("LS dash LA", "ls -la"),
            ("ls dash la src", "ls -la src"),
            ("ls star dot rs", "ls *.rs"),
            ("cd dash", "cd -"),
        ];
        for (said, typed) in cases {
            assert_eq!(plain(said).as_deref(), Some(typed), "{said}");
        }
        for request in [
            "List all files",
            "list all files.",
            "cd into the source folder",
            "ls all the files",
            "clear the build folder",
            "date of the last commit",
            "get the status",
            "git commit everything",
            "git diff against main",
            "Ellis called",
            "history of this file",
            "find big files",
            "cd back",
            "cd up",
            "cd home",
            "ls everything",
            "ls recursively",
            // Not harmless as typed, or not known to be: the card's.
            "git diff dash dash output equals main dot rs",
            "git fetch dash p",
            "git push",
            "git branch dash D main",
            "git branch main",
            "git stash",
            "history dash c",
            "tmux kill-server",
            "ls greater than out",
            "ls semicolon rm star",
            "cd $(x)",
            "pwd greater than out",
            "a b",
            "",
        ] {
            assert_eq!(plain(request), None, "{request}");
        }
    }

    #[test]
    fn a_line_break_or_control_character_never_comes_out() {
        assert_eq!(one_line("rm -rf x\nrm -rf y\r\x1b[A\t"), "rm -rf x rm -rf y [A");
        assert_eq!(as_typed("ls\npwd"), "ls pwd");
        // Upper case of another byte length: "ﬁﬁ" is 6 bytes, "FIFI" 4.
        assert_eq!(as_typed("echo dollar ﬁﬁ"), "echo $FIFI");
    }
}
