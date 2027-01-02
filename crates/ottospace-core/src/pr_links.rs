//! The pull requests a task is linked to: those its agent opened or its worktree's branch has
//! (`own`), and those its agent's commands named. Read from commands and their output by the
//! session readers, or said by the agent (`task_link_pr`). Numbers and repository names only.

use serde::{Deserialize, Serialize};

use crate::prs::slug;

/// The most a task keeps of its own, and as many its agent only named: past it the oldest go.
pub const MOST: usize = 60;
const GITHUB: &str = "https://github.com/";

/// A pull request a task is linked to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// `owner/name`, lower case. None: its command did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub number: u32,
    /// Opened by the task's agent, of its worktree's branch, or linked by its agent; else only named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
}

impl Link {
    /// What someone wrote for one: its URL (a page under it too), `owner/name#7`, `#7` or `7`.
    pub fn parse(text: &str) -> Option<Link> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix(GITHUB) {
            return at_url(rest);
        }
        let (repo, number) = text.rsplit_once('#').unwrap_or(("", text));
        let repo = if repo.is_empty() { None } else { Some(repo_named(repo)?) };
        let whole = number.bytes().all(|b| b.is_ascii_digit());
        Some(Link { repo, number: number.parse().ok().filter(|n| whole && *n > 0)?, own: false })
    }

    /// The same pull request, as far as both say: one with no repository is any of its number.
    pub fn same(&self, other: &Link) -> bool {
        let repos = self.repo.as_ref().zip(other.repo.as_ref());
        self.number == other.number && repos.is_none_or(|(a, b)| a == b)
    }
}

/// `owner/name`, checked, lower case.
fn repo_named(text: &str) -> Option<String> {
    slug(&format!("{GITHUB}{text}"))
}

/// The pull request of what follows `https://github.com/`: `o/r/pull/7`, whatever comes after.
fn at_url(rest: &str) -> Option<Link> {
    let mut parts = rest.splitn(4, '/');
    let (owner, name, kind, tail) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let repo = repo_named(&format!("{owner}/{name}")).filter(|_| kind == "pull")?;
    Some(Link { repo: Some(repo), number: leading(tail)?, own: false })
}

/// The number `text` starts with.
fn leading(text: &str) -> Option<u32> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    text[..end].parse().ok().filter(|n| *n > 0)
}

/// Adds `new` to `links`, each once: one named that is now its own becomes so, and one whose
/// repository was unknown learns it. True: something changed.
pub fn add(links: &mut Vec<Link>, new: impl IntoIterator<Item = Link>) -> bool {
    let before = links.clone();
    let new: Vec<Link> = new.into_iter().collect();
    for link in new.iter().cloned() {
        match links.iter_mut().find(|had| had.same(&link)) {
            Some(had) => {
                had.own |= link.own;
                had.repo = had.repo.take().or(link.repo);
            }
            None => links.push(link),
        }
    }
    // Each kind apart, those said again last: the same list read again changes nothing.
    for own in [true, false] {
        while links.iter().filter(|link| link.own == own).count() > MOST {
            let old = |link: &Link| link.own == own && !new.iter().any(|new| new.same(link));
            let Some(at) = links.iter().position(old).or_else(|| links.iter().position(|l| l.own == own)) else {
                break;
            };
            links.remove(at);
        }
    }
    *links != before
}

/// `command` without its here-documents' lines: text it writes (a file, a pull request's body), not runs.
fn run(command: &str) -> String {
    let mut lines = Vec::new();
    // The ends waited for, in order: a line may start several.
    let mut ends: Vec<&str> = Vec::new();
    for line in command.lines() {
        if let Some(end) = ends.first() {
            if line.trim() == *end {
                ends.remove(0);
            }
            continue;
        }
        lines.push(line);
        ends.extend(line.replace("<<<", "   ").match_indices("<<").filter_map(|(at, _)| tag(&line[at + 2..])));
    }
    lines.join("\n")
}

/// The end a here-document names, by what follows its `<<`: `EOF`, `-'END-1'`. `1 << 20` is a number.
fn tag(after: &str) -> Option<&str> {
    let after = after.trim_start_matches(['-', ' ', '\\']);
    let tag = match after.chars().next()? {
        quote @ ('\'' | '"') => after[1..].split(quote).next()?,
        _ => after.split(|c: char| c.is_whitespace() || ";&|<>()".contains(c)).next()?,
    };
    tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_').then_some(tag)
}

/// `before` without the words that may stand between a command's start and it: `GH_TOKEN=x`, `env`, `time`.
fn started(mut before: &str) -> &str {
    loop {
        before = before.trim_end_matches([' ', '\t']);
        let word = before.rsplit(|c: char| c.is_whitespace() || ";&|({\"'`".contains(c)).next().unwrap_or("");
        let set = word.split_once('=').is_some_and(|(name, _)| {
            name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        if !set && !matches!(word, "env" | "time" | "command" | "exec") {
            return before;
        }
        before = &before[..before.len() - word.len()];
    }
}

/// Whether `command` opens a pull request: `gh pr create` or `gh stack submit` where a command
/// starts, not in an argument (`rg "gh pr create"`). Codex's calls come as their script's text
/// (`{cmd:"gh pr create …"}`), where a quote after a colon starts one.
pub fn opens(command: &str) -> bool {
    let command = run(command);
    ["gh pr create", "gh stack submit"].iter().any(|opener| {
        command.match_indices(opener).any(|(at, _)| {
            let before = started(&command[..at]);
            let word = before.rsplit(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("");
            let quoted = before.strip_suffix(['"', '\'', '`']).map(str::trim_end);
            before.is_empty()
                || before.ends_with(['\n', ';', '&', '|', '(', '{', '!'])
                // A line's end written `\n` in a script's string.
                || before.ends_with("\\n")
                || quoted.is_some_and(|before| before.ends_with(':'))
                || matches!(word, "then" | "do" | "else")
        })
    })
}

/// The pull requests an opening command's output links: its own. e.g. `https://github.com/o/r/pull/7\n`.
/// Not one another command of its line printed as JSON: `{"url":"https://github.com/o/r/pull/3"}`.
pub fn opened(output: &str) -> Vec<Link> {
    let key = |before: &str| before.ends_with('"') && before.trim_end_matches(['\\', '"', ':', ' ']).ends_with("url");
    let own = output.match_indices(GITHUB).filter(|(at, _)| !key(&output[..*at]));
    let mut links = Vec::new();
    add(&mut links, own.filter_map(|(at, host)| at_url(&output[at + host.len()..])).map(|l| Link { own: true, ..l }));
    links
}

/// The pull requests every GitHub link in `text` names.
fn urls(text: &str) -> impl Iterator<Item = Link> + '_ {
    text.split(GITHUB).skip(1).filter_map(at_url)
}

/// A word without the quotes about it, or what a script closes right after it: `o/r"})` → `o/r`.
fn bare(word: &str) -> &str {
    let word = word.trim_start_matches(['"', '\'']);
    let end = word.find(|c: char| !c.is_ascii_alphanumeric() && !"-_./:#".contains(c)).unwrap_or(word.len());
    &word[..end]
}

/// The pull requests `command` names to gh: `gh pr view 7 --repo o/r`, `gh api repos/o/r/pulls/7/comments`,
/// a link. One that runs no gh names none.
pub fn named(command: &str) -> Vec<Link> {
    let command = run(command);
    let mut links = Vec::new();
    if !command.contains("gh ") {
        return links;
    }
    add(&mut links, urls(&command));
    for (at, path) in command.match_indices("/pulls/") {
        let Some(number) = leading(&command[at + path.len()..]) else { continue };
        // `repos/o/r/pulls/7`; `$R/pulls/7` says no repository.
        let word = command[..at].rsplit(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`')).next();
        let repo = word.and_then(|word| word.trim_start_matches('/').strip_prefix("repos/")).and_then(repo_named);
        add(&mut links, [Link { repo, number, own: false }]);
    }
    for (at, run) in command.match_indices("gh pr ") {
        let line = command[at + run.len()..].split(['\n', ';', '|', '&']).next().unwrap_or("");
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(number) = words.get(1).and_then(|word| Link::parse(bare(word))).filter(|link| link.repo.is_none())
        else {
            continue;
        };
        let flag = words.iter().position(|word| matches!(*word, "--repo" | "-R"));
        let repo = flag.and_then(|at| words.get(at + 1)).copied();
        let repo = repo.or_else(|| words.iter().find_map(|word| word.strip_prefix("--repo=")));
        add(&mut links, [Link { repo: repo.map(bare).and_then(repo_named), ..number }]);
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(repo: &str, number: u32, own: bool) -> Link {
        Link { repo: Some(repo).filter(|r| !r.is_empty()).map(String::from), number, own }
    }

    #[test]
    fn one_is_written_as_its_url_or_its_number() {
        for (text, want) in [
            ("https://github.com/UiPath/App/pull/7645", Some(link("uipath/app", 7645, false))),
            ("https://github.com/o/r/pull/7/files#diff", Some(link("o/r", 7, false))),
            ("o/r#7", Some(link("o/r", 7, false))),
            (" #7 ", Some(link("", 7, false))),
            ("7", Some(link("", 7, false))),
            ("https://github.com/o/r/issues/7", None),
            ("https://evil.com/o/r/pull/7", None),
            ("../r#7", None),
            ("#0", None),
            ("7a", None),
            ("+7", None),
            ("", None),
        ] {
            assert_eq!(Link::parse(text), want, "{text}");
        }
    }

    #[test]
    fn a_command_opens_one_only_where_it_runs() {
        for run in [
            "gh pr create --draft",
            "git push -u origin x && gh pr create --draft",
            "U=$(gh pr create -t x)",
            "cd app\n  gh stack submit --auto",
            "for b in a b; do gh pr create -H $b; done",
            r#"await tools.exec_command({cmd:"gh pr create --draft"})"#,
            r#"{"cmd": "gh pr create --draft"}"#,
            r#"{cmd:"git push\ngh pr create"}"#,
            "GH_TOKEN=x gh pr create",
            "git push; env A=1 B=2 time gh pr create",
        ] {
            assert!(opens(run), "{run}");
        }
        for not in [
            r#"rg "gh pr create" docs"#,
            "echo gh pr create",
            "echo A=1 gh pr create",
            "gh pr view 7",
            "grep -e 'gh pr create' x",
        ] {
            assert!(!opens(not), "{not}");
        }
        let written = "cat > a.md <<'EOF'\ngh pr create\ngh pr view 7\nEOF\ngit add a.md";
        assert!(!opens(written) && named(written).is_empty());
        let body = "gh pr create --body \"$(cat <<'EOF'\nLike gh pr view 7\nEOF\n)\" && gh pr view 8";
        assert!(opens(body));
        assert_eq!(named(body), [link("", 8, false)]);
        let two = "paste <<'END-1' <<B\ngh pr view 1\nEND-1\ngh pr view 2\nB\ngh pr view 3 <<<é";
        assert_eq!(named(two), [link("", 3, false)]);
    }

    #[test]
    fn what_opening_printed_is_its_own_a_long_stack_too_but_not_what_was_read_as_json() {
        let out = r#""branch set up\nhttps://github.com/O/r/pull/66\nhttps://github.com/O/r/pull/67\n""#;
        assert_eq!(opened(out), [link("o/r", 66, true), link("o/r", 67, true)]);
        let stack: String = (1..=20).map(|n| format!("https://github.com/o/r/pull/{n}\n")).collect();
        assert_eq!(opened(&stack).len(), 20);
        let mixed = r#""{\"url\":\"https://github.com/o/r/pull/3\"}\nhttps://github.com/o/r/pull/7\n""#;
        assert_eq!(opened(mixed), [link("o/r", 7, true)]);
    }

    #[test]
    fn a_command_names_those_it_asks_gh_about() {
        for (command, want) in [
            ("gh pr view 7645 --repo UiPath/app --json title", vec![link("uipath/app", 7645, false)]),
            ("gh pr checks 7 | grep fail; gh pr diff 8 -R o/r", vec![link("", 7, false), link("o/r", 8, false)]),
            ("gh api repos/o/r/pulls/9/comments", vec![link("o/r", 9, false)]),
            ("R=repos/o/r; gh api \"$R/pulls/9\"", vec![link("", 9, false)]),
            ("gh pr view https://github.com/o/r/pull/3", vec![link("o/r", 3, false)]),
            (r#"{cmd:"gh pr view 7"}"#, vec![link("", 7, false)]),
            (r#"{cmd:"gh pr view 7 --repo o/r"}"#, vec![link("o/r", 7, false)]),
            ("gh pr list --limit 30", vec![]),
            ("curl https://github.com/o/r/pull/3", vec![]),
        ] {
            assert_eq!(named(command), want, "{command}");
        }
    }

    #[test]
    fn one_named_then_opened_is_its_own_once_and_the_named_go_first() {
        let mut links = Vec::new();
        assert!(add(&mut links, [link("", 7, false)]));
        assert!(add(&mut links, [link("o/r", 7, true)]));
        assert!(!add(&mut links, [link("o/r", 7, false), link("", 7, false)]));
        assert_eq!(links, [link("o/r", 7, true)]);
        // Another repository's of the same number is another.
        add(&mut links, [link("o/x", 7, false)]);
        assert_eq!(links.len(), 2);
        add(&mut links, (100..100 + MOST as u32).map(|n| link("o/r", n, false)));
        assert_eq!((links.len(), &links[0]), (MOST + 1, &link("o/r", 7, true)));
        // The same full list again: no news, nothing goes.
        let named = links[1..].to_vec();
        assert!(!add(&mut links, named));
    }
}
