//! The variables this machine's user gives every task here (`API_KEY`, a feed's token): `.env` text read to
//! names and values, and which names no task may be given.

/// The most kept, all names and values together.
pub const MOST: usize = 64 * 1024;
/// The longest text read for them: names, quotes and comments apart, no more than is kept.
pub const TEXT_MOST: usize = 4 * MOST;
/// What the worker, or the runner it confines, is found and held by.
const HELD: [&str; 11] = [
    "HOME",
    "PATH",
    "SHELL",
    "USER",
    "LOGNAME",
    "BUN_OPTIONS",
    "USERPROFILE",
    "PATHEXT",
    "COMSPEC",
    "SYSTEMROOT",
    "NODE_OPTIONS",
];
const HELD_STARTS: [&str; 6] = ["OTTOSPACE_", "LD_", "DYLD_", "CLAUDE_", "ANTHROPIC_", "CODEX_"];

/// Its value is never in `Debug`: a log or a panic would hold it.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for Variable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}=…", self.name)
    }
}

/// Why no task may be given a variable of this name.
pub fn refused(name: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || !name.chars().all(plain) {
        return Some("a name is letters, digits and _, and starts with no digit".into());
    }
    let upper = name.to_ascii_uppercase();
    let held = HELD.contains(&upper.as_str()) || HELD_STARTS.iter().any(|start| upper.starts_with(start));
    held.then(|| format!("{name} is not one a task may be given: the worker or its agent runs by it"))
}

/// `text` as a `.env` file's: `NAME=value` a line, `export ` before it or not, `#` lines and empty ones
/// passed over; a value in quotes without them, over several lines too (`\n` a line break in double ones). Nothing
/// is expanded: `$X` stays. The last of a name counts. `Err` names the line, never what it says.
pub fn parse(text: &str) -> Result<Vec<Variable>, String> {
    let (mut found, mut at): (Vec<Variable>, usize) = (Vec::new(), 1);
    let mut left = text.trim_start_matches('\u{feff}');
    while !left.is_empty() {
        let (line, after) = left.split_once('\n').unwrap_or((left, ""));
        let (first, bad) = (line.trim(), |why: &str| format!("line {at}: {why}"));
        if first.is_empty() || first.starts_with('#') {
            (left, at) = (after, at + 1);
            continue;
        }
        let first = first.strip_prefix("export ").map_or(first, str::trim_start);
        let (name, value) = first.split_once('=').ok_or_else(|| bad("not NAME=value"))?;
        let name = name.trim_end();
        // A name refused for its letters may be a value pasted alone: not said.
        if let Some(why) = refused(name) {
            return Err(bad(&why));
        }
        if value_alone(name, value.trim()) {
            return Err(bad("a value alone? It needs NAME= before it (an empty one: NAME=\"\")"));
        }
        let (value, rest) = match value.trim_start().chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => {
                let opens = left.find('=').and_then(|eq| Some(eq + left[eq..].find(quote)? + 1)).unwrap_or(left.len());
                let (value, rest) = quoted(&left[opens..], quote).ok_or_else(|| bad("its quote does not end"))?;
                let (tail, rest) = rest.split_once('\n').unwrap_or((rest, ""));
                if !tail.trim().is_empty() && !tail.trim_start().starts_with('#') {
                    return Err(bad("more after its quote"));
                }
                (value, rest)
            }
            None => (plain(value), after),
        };
        if value.contains('\0') {
            return Err(bad("its value holds a NUL"));
        }
        at += left[..left.len() - rest.len()].matches('\n').count().max(1);
        left = rest;
        set(&mut found, Variable { name: name.into(), value });
    }
    Ok(found)
}

/// Whether `name=value` reads as a secret copied with no name: base64 and base32 end in `=`.
fn value_alone(name: &str, value: &str) -> bool {
    let has = |is: fn(&char) -> bool| name.chars().any(|c| is(&c));
    let mixed = has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase);
    let looks = (mixed && has(char::is_ascii_digit)) || (name.len() >= 16 && (mixed || !name.contains('_')));
    value.trim_matches('=').is_empty() && (!value.is_empty() || looks)
}

/// `all` as text `parse` reads back the same: no comment, and nothing a later line replaced.
pub fn write(all: &[Variable]) -> String {
    let escaped = |value: &str| {
        let mut out = String::new();
        for c in value.chars() {
            match c {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '"' | '\\' => out.extend(['\\', c]),
                c => out.push(c),
            }
        }
        out
    };
    all.iter().map(|v| format!("{}=\"{}\"\n", v.name, escaped(&v.value))).collect()
}

/// A value in no quotes: a `#` after a space begins a comment, one in a word does not.
fn plain(value: &str) -> String {
    let comment = value.char_indices().find(|(at, c)| *c == '#' && value[..*at].ends_with(char::is_whitespace));
    value[..comment.map_or(value.len(), |(at, _)| at)].trim().into()
}

/// What is up to the closing `quote`, and what follows it.
fn quoted(text: &str, quote: char) -> Option<(String, &str)> {
    let (mut out, mut chars) = (String::new(), text.chars());
    loop {
        match chars.next()? {
            c if c == quote => return Some((out, chars.as_str())),
            '\\' if quote == '"' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                c @ ('"' | '\\' | '$') => out.push(c),
                c => out.extend(['\\', c]),
            },
            // A Windows file's line break.
            '\r' if chars.as_str().starts_with('\n') => {}
            c => out.push(c),
        }
    }
}

/// Whether two names are one variable: on Windows whatever their case.
pub fn same(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.eq_ignore_ascii_case(b))
}

fn set(all: &mut Vec<Variable>, new: Variable) {
    match all.iter_mut().find(|v| same(&v.name, &new.name)) {
        Some(v) => *v = new,
        None => all.push(new),
    }
}

/// `new` over `all`, in the order of their names.
pub fn merge(mut all: Vec<Variable>, new: Vec<Variable>) -> Result<Vec<Variable>, String> {
    new.into_iter().for_each(|v| set(&mut all, v));
    all.sort_by(|a, b| a.name.cmp(&b.name));
    match all.iter().map(|v| v.name.len() + v.value.len()).sum::<usize>() > MOST {
        true => Err(format!("too much: {} KB of variables at most", MOST / 1024)),
        false => Ok(all),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, String)> {
        parse(text).unwrap().into_iter().map(|v| (v.name, v.value)).collect()
    }

    #[test]
    fn a_dotenv_file_is_read_as_its_tools_read_it() {
        let text = "\u{feff}# made up\n\nA=1\nexport B = two words # said\r\nC='a # b $X'\nD=\"x\\ny\\\"z\\d\" # e\nE=\nF=a#b=c\nG= # none\nA=2\nH=#h\nI=x\t# y # z\nJ=\"-- a\r\nb --\"\nK='$X\n'\nL=l";
        let want = [("A", "2"), ("B", "two words"), ("C", "a # b $X"), ("D", "x\ny\"z\\d"), ("E", ""), ("F", "a#b=c")];
        let want = want
            .into_iter()
            .chain([("G", ""), ("H", "#h"), ("I", "x"), ("J", "-- a\nb --"), ("K", "$X\n"), ("L", "l")])
            .map(|(n, v)| (n.to_string(), v.to_string()));
        let want: Vec<_> = want.collect();
        assert_eq!(read(text), want);
        assert_eq!(read(&write(&parse(text).unwrap())), want, "written, it reads the same");
        assert_eq!(write(&parse("# T=old\nA=1\nA='2'").unwrap()), "A=\"2\"\n");
    }

    /// Why not, by its line; what was pasted is never in it.
    #[test]
    fn a_line_that_is_none_is_named_and_not_repeated() {
        for text in [
            "A=1\ns3cret",
            "A=1\ns3-cret=x",
            "A=1\nB=\"s3cret",
            "A=1\nB='s3cret' more",
            "A=1\nB=s3cret\0",
            "A=1\nczNjcmV0VG9rZW4s3==",
            "A=1\ns3cREt=",
            "A=1\nJBSWY3DPEHPK3PXPs3==",
            "A=1\nJBSWY3DPEHPK3PXP=",
            "A=1\ns3_aB_cret_of_a_Fernet=",
        ] {
            let why = parse(text).unwrap_err();
            assert!(why.starts_with("line 2: ") && !why.contains("s3"), "{why}");
        }
        assert!(parse("A='1\n2'\n\nB").unwrap_err().starts_with("line 4: "));
    }

    #[test]
    fn what_the_worker_runs_by_is_never_a_tasks_to_get() {
        for name in
            ["PATH", "Path", "HOME", "USER", "LD_PRELOAD", "OTTOSPACE_HOME", "CLAUDE_CONFIG_DIR", "ANTHROPIC_API_KEY"]
        {
            assert!(refused(name).is_some_and(|why| why.contains(name)), "{name}");
        }
        for name in ["", "1A", "A-B", "A B", "É"] {
            assert!(refused(name).is_some(), "{name}");
        }
        assert!(refused("UIP_TOKEN").is_none() && refused("_a1").is_none());
    }

    #[test]
    fn new_ones_replace_and_add_and_have_a_limit() {
        let one = |name: &str, value: &str| Variable { name: name.into(), value: value.into() };
        let all = merge(vec![one("B", "1"), one("A", "1")], vec![one("B", "2"), one("C", "3")]).unwrap();
        assert_eq!(all, [one("A", "1"), one("B", "2"), one("C", "3")]);
        let cased = merge(vec![one("a", "old")], vec![one("A", "new")]).unwrap();
        assert_eq!(cased.len(), if cfg!(windows) { 1 } else { 2 });
        assert!(cased.contains(&one("A", "new")));
        assert_eq!(format!("{all:?}"), "[A=…, B=…, C=…]");
        assert!(merge(all, vec![one("D", &"x".repeat(MOST))]).is_err());
    }
}
