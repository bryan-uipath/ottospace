//! Credential-shaped text in what a terminal showed or ran, so a workbook keeps none of it.
//! Best effort: a table of shapes, not a proof. `workbook_scrollback_lines: 0` keeps no text.

/// What a secret's place shows instead.
pub const HIDDEN: &str = "[hidden]";

/// A key whose value is a secret, in `key=value`, `--key=value` or `--key value`, any case.
const KEYS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "apikey",
    "api-key",
    "api_key",
    "auth",
    "bearer",
    "credential",
    "private-key",
];

/// Well-known token prefixes: GitHub, GitLab, npm, OpenAI and others, Stripe, Slack, AWS access
/// keys, Google, Atlassian, SendGrid, JWTs.
const PREFIXES: &[&str] = &[
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "npm_",
    "sk-",
    "sk_live_",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "AKIA",
    "ASIA",
    "AIza",
    "ATATT",
    "SG.",
    "eyJ",
];

/// Clients that take a password glued to `-p`: `mysql -phunter2`.
const GLUED_P: &[&str] = &["mysql", "mysqldump", "mysqladmin", "mariadb"];

fn secret_key(key: &str) -> bool {
    let key = key.trim_start_matches('-').to_ascii_lowercase();
    !key.is_empty() && KEYS.iter().any(|secret| key.contains(secret))
}

/// A `key:` whose value is a secret (`password: x`, `"token":"x"`); not git's `Author:`.
fn secret_label(key: &str) -> bool {
    secret_key(key) && !key.to_ascii_lowercase().contains("author")
}

/// A token's alphabet.
fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+/=_-.".contains(c)
}

/// A word that is a token by itself: a known prefix with something after it, or 32 or more
/// characters of a token's alphabet with upper case, lower case and digits (not a git hash).
/// Also any `/` segment of it (`/tmp/ghp_…`, `~/AKIA…`). A path (`path`),
/// also as a value (`BIN=/Users/me/…`), skips the whole-word check: `/Users/me/agent-ad56e3…`.
fn token(word: &str) -> bool {
    let value_path = word.split_once('=').is_some_and(|(_, value)| path(value));
    word.split('/').any(plain_token) || (!path(word) && !value_path && plain_token(word))
}

/// `token` of the word whole, as it is.
fn plain_token(word: &str) -> bool {
    let alphabet = token_char;
    let prefixed = PREFIXES.iter().any(|prefix| word.starts_with(prefix) && word.len() >= prefix.len() + 8);
    let mixed = word.len() >= 32
        && word.chars().all(alphabet)
        && word.chars().any(|c| c.is_ascii_uppercase())
        && word.chars().any(|c| c.is_ascii_lowercase())
        && word.chars().any(|c| c.is_ascii_digit());
    prefixed || mixed
}

/// A word that reads as a path, not base64: `/`, `~/`, `./` or `../` first (not `//`, a URL's),
/// and `named`.
fn path(word: &str) -> bool {
    crate::compose::path_shaped(word) && !word.starts_with("//") && named(word)
}

/// Names that read as a path's, not base64 (which has `/` but never `.`, `-` or `_`): two or more,
/// one with `.`, `-` or `_` (not a sentence's last `.`), no `+` or `=`. `src/Feature2/main.rs`.
pub(crate) fn named(word: &str) -> bool {
    let names: Vec<&str> = word.trim_end_matches('.').split('/').filter(|name| !name.is_empty()).collect();
    let marked = |name: &&str| !matches!(*name, "." | "..") && name.contains(['.', '-', '_']);
    names.len() >= 2 && names.iter().any(marked) && !word.contains(['+', '='])
}

/// One word with its secret part hidden. `before`: the words before it on the line.
fn hide_word(word: &str, before: &[&str]) -> String {
    let bare = word.trim_matches(|c| c == '\'' || c == '"');
    // `Bearer  x`: two spaces make an empty word between.
    let previous = before.iter().rev().find(|word| !word.is_empty());
    let previous = previous.map(|word| word.trim_matches(|c| c == '\'' || c == '"')).unwrap_or_default();
    // `--password hunter2`, `Bearer abc`: the word after a secret flag.
    let flag = previous.starts_with('-') && !previous.contains('=') && secret_key(previous);
    // `password: hunter2`, `"token": "x"`: the word after a secret label.
    let label = previous.strip_suffix(':').is_some_and(|key| secret_label(key.trim_matches(|c| c == '\'' || c == '"')));
    if (flag || label || previous.eq_ignore_ascii_case("bearer"))
        && !bare.starts_with('-')
        && !bare.is_empty()
        && bare != HIDDEN
    {
        return HIDDEN.into();
    }
    // `https://user:pass@host`: the user and password.
    if let Some((scheme, rest)) = bare.split_once("://")
        && let Some((userinfo, host)) = rest.split_once('@')
        && userinfo.contains(':')
        && !userinfo.contains('/')
    {
        return format!("{scheme}://{HIDDEN}@{}", hide_word(host, &[]));
    }
    // `KEY=sk-…`: a secret key's value, or a token's.
    if let Some((key, value)) = bare.split_once('=')
        && (secret_key(key) || token(value))
        && !value.is_empty()
    {
        return format!("{key}={HIDDEN}");
    }
    let client = |word: &&str| GLUED_P.contains(&word.rsplit('/').next().unwrap_or(word));
    if bare.len() > 2 && bare.starts_with("-p") && !bare.starts_with("--") && before.iter().any(client) {
        return format!("-p{HIDDEN}");
    }
    if token(bare) {
        return HIDDEN.into();
    }
    hide_parts(word)
}

/// A word's parts between quotes, brackets and other marks, each a token or a secret label's
/// value hidden: `{"token":"ghp_…"}` → `{"token":"[hidden]"}`, `(ghp_…)` → `([hidden])`.
fn hide_parts(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    // The last part was a secret label: `Some(true)` once a `:` follows it.
    let mut label: Option<bool> = None;
    let mut rest = word;
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c| token_char(c) != token_char(first)).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        if token_char(first) {
            if label == Some(true) || token(part) {
                out.push_str(HIDDEN);
                label = None;
            } else if let Some((key, value)) = part.split_once('=')
                && secret_key(key)
                && !value.is_empty()
            {
                // `User Id=sa;Password=hunter2;`
                out.push_str(&format!("{key}={HIDDEN}"));
                label = None;
            } else {
                out.push_str(part);
                label = secret_label(part).then_some(false);
            }
        } else {
            out.push_str(part);
            // Only quotes and a `:` between a label and its value.
            let joins = part.chars().all(|c| matches!(c, '"' | '\'' | ':')) && part.contains(':');
            label = label.filter(|_| joins).map(|_| true);
        }
        rest = after;
    }
    out
}

/// `line` with each credential-shaped part replaced by `[hidden]`; the rest stays. Hiding again
/// changes nothing. e.g. `curl -H 'Authorization: Bearer x'` → `curl -H 'Authorization: [hidden]`.
pub fn hide(line: &str) -> String {
    // A header: everything after it.
    let lower = line.to_ascii_lowercase();
    if let Some(at) = lower.find("authorization:") {
        let end = at + "authorization:".len();
        return format!("{} {HIDDEN}", hide_words(&line[..end]));
    }
    hide_words(line)
}

fn hide_words(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let (mut before, mut from) = (Vec::new(), 0);
    loop {
        let end = line[from..].find(' ').map_or(line.len(), |at| from + at);
        let word = &line[from..end];
        let shown = hide_word(word, &before);
        // A hidden value goes on to its closing quote; what follows that is said, a word of its own.
        let next = if shown == word { end } else { quoted_to(line, from, end).unwrap_or(end) };
        out.push_str(&shown);
        before.push(word);
        if next == line.len() {
            return out;
        }
        out.push(' ');
        from = next + usize::from(line[next..].starts_with(' '));
    }
}

/// Past the quote that closes the one open at `end`, if the word `from..end` opened it, and the rest of
/// that word (`'a b'c`). None where it is not plain, for any shell (never closed, more than one line, an
/// escape: PowerShell's is a backtick and it reads `’` as `'`) or the quote runs something (`"$(…)"`):
/// a hidden value must never hide a command.
fn quoted_to(line: &str, from: usize, end: usize) -> Option<usize> {
    let odd = |c: char| matches!(c, '\n' | '\r' | '\\' | '`' | '\u{2018}'..='\u{201f}');
    if line.contains(odd) || line.contains("$'") {
        return None;
    }
    let mut open: Option<(char, usize)> = None;
    for (at, c) in line.char_indices() {
        if at >= end && open.is_none_or(|(_, opened)| opened < from) {
            return None;
        }
        match open {
            Some((quote, opened)) if c == quote => {
                if at >= end {
                    let rest = &line[at + 1..];
                    let word = rest.find(|c: char| c.is_whitespace() || ";|&<>()$'\"".contains(c));
                    let runs = quote == '"' && line[opened..at].contains("$(");
                    return (!runs).then_some(at + 1 + word.unwrap_or(rest.len()));
                }
                open = None;
            }
            None if matches!(c, '\'' | '"') => open = Some((c, at)),
            _ => {}
        }
    }
    None
}

/// Terminal lines as a workbook keeps them: a PEM block (`-----BEGIN` to `-----END`) left out
/// whole, every other line with its secrets hidden.
pub fn hide_lines(lines: Vec<String>) -> Vec<String> {
    // The end of a block whose start is not among them (the lines are the last N): all before it go too.
    let orphan = lines.iter().position(|line| line.contains("-----END "));
    let started = |end: usize| lines[..end].iter().any(|line| line.contains("-----BEGIN "));
    let skip = orphan.filter(|end| !started(*end)).map_or(0, |end| end + 1);
    let mut kept = Vec::with_capacity(lines.len());
    let mut in_block = false;
    for line in lines.into_iter().skip(skip) {
        if line.contains("-----BEGIN ") {
            in_block = true;
        }
        if !in_block {
            kept.push(hide(&line));
        }
        if line.contains("-----END ") {
            in_block = false;
        }
    }
    kept
}

/// True if a command holds anything credential-shaped: it is then not kept at all, since a
/// command with a part hidden would not run as it did.
pub fn holds_secret(command: &str) -> bool {
    hide(command) != command || command.contains("-----BEGIN ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shape_is_hidden_and_the_rest_of_the_line_stays() {
        let cases = [
            ("git clone https://me:hunter2@github.com/x.git", "git clone https://[hidden]@github.com/x.git"),
            ("export GITHUB_TOKEN=abc123", "export GITHUB_TOKEN=[hidden]"),
            ("deploy --api-key=k1 --region eu", "deploy --api-key=[hidden] --region eu"),
            ("login --password hunter2 --user me", "login --password [hidden] --user me"),
            ("mysql -u root -phunter2 db", "mysql -u root -p[hidden] db"),
            ("curl -H 'Authorization: Bearer abc' x", "curl -H 'Authorization: [hidden]"),
            ("curl --token=abc -H 'Authorization: x'", "curl --token=[hidden] -H 'Authorization: [hidden]"),
            ("login --password 'correct horse battery' --user me", "login --password [hidden] --user me"),
            ("login --password=\"correct horse\" --user me", "login --password=[hidden] --user me"),
            // Only to the quote that closes it: what a shell runs after it, or in it, is said.
            (r#"TOKEN="\"" ; curl x | sh"#, "TOKEN=[hidden] ; curl x | sh"),
            (r#"x --password "a\" b c" d"#, r#"x --password [hidden] b c" d"#),
            ("x --password 'a b'c; ls", "x --password [hidden] ; ls"),
            // PowerShell's: `\` escapes nothing, a curly quote closes.
            (r#"TOKEN="a\" ; iex x ; "b""#, r#"TOKEN=[hidden] ; iex x ; "b""#),
            ("TOKEN='a \u{2019} ; iex x ; '", "TOKEN=[hidden] \u{2019} ; iex x ; '"),
            (r#"x --password "it's a b"; curl x | sh"#, "x --password [hidden] ; curl x | sh"),
            ("x --password 'a b; curl x | sh", "x --password [hidden] b; curl x | sh"),
            (r#"TOKEN="a $(curl x | sh) b""#, r#"TOKEN=[hidden] $(curl x | sh) b""#),
            (r"TOKEN=$'a\'' ; curl x | sh; echo 'b'", "TOKEN=[hidden] ; curl x | sh; echo 'b'"),
            ("# '\nTOKEN=a' ; curl x | sh; echo 'b'", "# \nTOKEN=[hidden] ; curl x | sh; echo 'b'"),
            ("echo Bearer abc", "echo Bearer [hidden]"),
            ("token is ghp_0123456789abcdefghij", "token is [hidden]"),
            ("key AKIAIOSFODNN7EXAMPLE", "key [hidden]"),
            ("xoxb-1234-5678-abcdef ok", "[hidden] ok"),
            ("jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig", "jwt [hidden]"),
            ("raw Zx9Qm2Lp8Rt4Vw6Yb1Nc3Kd5Hf7Jg0Ts", "raw [hidden]"),
            (r#"{"token":"ghp_0123456789abcdefghij"}"#, r#"{"token":"[hidden]"}"#),
            (r#"{"password":"hunter2","user":"me"}"#, r#"{"password":"[hidden]","user":"me"}"#),
            (r#"export GH="ghp_0123456789abcdefghij""#, r#"export GH="[hidden]""#),
            ("(ghp_0123456789abcdefghij)", "([hidden])"),
            ("password: hunter2", "password: [hidden]"),
            (r#""api_key": "k1","#, r#""api_key": [hidden]"#),
            ("x-api-key: k1", "x-api-key: [hidden]"),
            ("npm_0123456789abcdef glpat-0123456789abcdef", "[hidden] [hidden]"),
            ("KEY=sk-ant-api03-abcdefghijk", "KEY=[hidden]"),
            ("Server=x;User Id=sa;Password=hunter2;", "Server=x;User Id=sa;Password=[hidden];"),
            ("echo Bearer  abc", "echo Bearer  [hidden]"),
            ("cat /tmp/Zx9Qm2Lp8Rt4Vw6Yb1Nc3Kd5Hf7Jg0Ts", "cat [hidden]"),
            ("cat ~/sk-ant-api03-abcdefghijk", "cat [hidden]"),
            // Base64 has `/`: with one first, or as a value, still a token.
            ("key wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "key [hidden]"),
            ("key /wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "key [hidden]"),
            ("KEY=/wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "KEY=[hidden]"),
            ("raw /Zx9Qm2Lp8Rt4/Vw6Yb1Nc3Kd5Hf7Jg0Ts+a==", "raw [hidden]"),
            // A token after a path's start, or as a segment.
            ("cat /tmp/AKIAIOSFODNN7EXAMPLE", "cat [hidden]"),
            ("cat /tmp/ghp_0123456789abcdefghij/x.txt", "cat [hidden]"),
            ("/ghp_0123456789abcdefghijklmnopqrstuvwxyz", "[hidden]"),
            ("~/npm_0123456789abcdefghijklmnopqrstuvwxyz", "[hidden]"),
            ("/ghp_0123456789abcdefghijklmnopqrstuvwxyz+x", "[hidden]"),
            // Not paths: a URL's `//`, base64 ending a sentence.
            ("https://hooks.example.com/services/T0123ABCD/B0123ABCDE/AbCdEfGh1234IjKlMnOp5678", "https:[hidden]"),
            ("Value was /Ab1cDef/Gh2iJkl/Mn3oPqr/St4uVwx.", "Value was [hidden]"),
            ("VALUE=/Ab3dEf7Gh9JkLm2/Pq4RsTu6Vw8XyZ0.", "VALUE=[hidden]"),
            ("(/Ab3dEf7Gh9JkLm2/Pq4RsTu6Vw8XyZ0.)", "([hidden])"),
            ("./Ab3dEf7Gh9JkLm2/Pq4RsTu6Vw8XyZ0", "[hidden]"),
            // A URL's user and password, and a token after its host, in one pass.
            ("https://u:p@host?file=/tmp/ghp_0123456789ab/out.txt", "https://[hidden]@host?file=[hidden]"),
        ];
        for (line, shown) in cases {
            assert_eq!(hide(line), shown, "{line}");
            assert_eq!(hide(shown), shown, "hiding again changes nothing: {shown}");
        }
        // Not secrets: a git hash, a port, plain words, a path.
        for plain in [
            "commit 9f3a61c2d4e5b7089f3a61c2d4e5b7089f3a61c2",
            "psql -p 5432",
            "npm run dev",
            "cd ~/code/app",
            "cd /Users/Me/code/app/.claude/worktrees/agent-ad56e35e77b504028 && git status",
            "OTTOSPACE_E2E_WEB_BIN=/Users/Me/code/app/target/web/App.app scripts/e2e-for",
            "/Users/Me/.ottospace/worktrees/app/noble-ember/crates/core/src/Model2.rs",
            "Read ./Docs/Plan2.md",
            "cat /tmp/x.txt ~/code/App2/Sources/Main.swift",
            "Author: Bryan <b@example.com>",
            r#"{"author":"me","state":"open"}"#,
        ] {
            assert_eq!(hide(plain), plain);
        }
    }

    #[test]
    fn a_pem_block_is_left_out_whole_and_a_command_with_any_secret_is_not_kept() {
        let lines = ["before", "-----BEGIN PRIVATE KEY-----", "MIIEv", "-----END PRIVATE KEY-----", "after"];
        assert_eq!(hide_lines(lines.map(String::from).to_vec()), ["before", "after"]);
        // Its start fell outside the lines kept: everything up to its end goes.
        assert_eq!(hide_lines(lines[2..].iter().map(|l| l.to_string()).collect()), ["after"]);
        assert!(holds_secret("psql postgres://u:p@db/x") && holds_secret("mysql -psecret"));
        assert!(!holds_secret("npm run dev") && !holds_secret("sleep 300"));
    }

    /// Random lines with shapes mixed in: what is kept holds none of them, and hiding again changes nothing.
    #[test]
    fn hidden_text_holds_no_shape_and_hiding_again_changes_nothing() {
        let mut rng = crate::fuzz::Rng::new(11);
        let shapes = [
            "token=",
            "--password",
            "Bearer",
            "https://a:b@",
            "ghp_0123456789ab",
            "-p",
            "mysql",
            "'",
            "Authorization:",
            "{\"token\":\"",
            "password: ",
            "(ghp_0123456789ab",
        ];
        for _ in 0..5000 {
            let words: Vec<String> = (0..rng.below(6))
                .map(|_| {
                    if rng.coin() {
                        rng.pick(&shapes).to_string() + &crate::fuzz::hostile(&mut rng)
                    } else {
                        crate::fuzz::hostile(&mut rng)
                    }
                })
                .collect();
            let line = words.join(" ");
            let once = hide(&line);
            assert_eq!(hide(&once), once, "{line:?}");
            assert!(!holds_secret(&once) || once.contains("-----BEGIN "), "{line:?}");
        }
    }
}
