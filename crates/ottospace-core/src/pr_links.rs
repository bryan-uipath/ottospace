//! The pull requests a task is linked to: those its agent opened or its worktree's branch has
//! (`own`), and those its agent's commands named. Read from commands and their output by the
//! session readers, or said by the agent (`task_link_pr`). Numbers and repository names only.

use serde::{Deserialize, Serialize};

use crate::prs::{plain, slug};

/// The most a task keeps: past it the oldest its agent only named go first.
pub const MOST: usize = 60;
/// More links than this in one opening command's output are a list it printed too, not what it opened.
const MOST_OPENED: usize = 8;

/// Why a client's `TaskPrs` as read from a session is refused.
pub(crate) const SHELLS_READ: &str = "only ottospace reads sessions";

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
        if let Some(rest) = text.strip_prefix("https://github.com/") {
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
    slug(&format!("https://github.com/{text}"))
}

/// The pull request of what follows `https://github.com/`: `o/r/pull/7`, whatever comes after.
fn at_url(rest: &str) -> Option<Link> {
    let mut parts = rest.splitn(4, '/');
    let (owner, name, kind, tail) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (kind == "pull" && plain(owner) && plain(name)).then_some(())?;
    Some(Link { repo: repo_named(&format!("{owner}/{name}")), number: leading(tail)?, own: false })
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
    for link in new {
        match links.iter_mut().find(|had| had.same(&link)) {
            Some(had) => {
                had.own |= link.own;
                had.repo = had.repo.take().or(link.repo);
            }
            None => links.push(link),
        }
    }
    while links.len() > MOST {
        let oldest = links.iter().position(|link| !link.own).unwrap_or(0);
        links.remove(oldest);
    }
    *links != before
}

/// `command` without its here-documents' lines: text it writes (a file, a pull request's body), not runs.
fn run(command: &str) -> String {
    let mut lines = Vec::new();
    let mut end: Option<&str> = None;
    for line in command.lines() {
        if let Some(tag) = end {
            end = Some(tag).filter(|tag| line.trim() != *tag);
            continue;
        }
        lines.push(line);
        // `<<EOF`, `<<-'EOF'`; not `<<<`.
        let tag = line.split_once("<<").map(|(_, rest)| rest.trim_start_matches(['-', ' ', '\'', '"', '\\']));
        end = tag.and_then(|tag| tag.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next());
        // `1 << 20` is a number.
        end = end.filter(|tag| tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'));
    }
    lines.join("\n")
}

/// Whether `command` opens a pull request: `gh pr create` or `gh stack submit` where a command
/// starts, not in an argument (`rg "gh pr create"`). Codex's calls come as their script's text
/// (`{cmd:"gh pr create …"}`), where a quote after a colon starts one.
pub fn opens(command: &str) -> bool {
    let command = run(command);
    ["gh pr create", "gh stack submit"].iter().any(|opener| {
        command.match_indices(opener).any(|(at, _)| {
            let before = command[..at].trim_end_matches([' ', '\t']);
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
pub fn opened(output: &str) -> Vec<Link> {
    let mut links = Vec::new();
    add(&mut links, urls(output).map(|link| Link { own: true, ..link }));
    if links.len() > MOST_OPENED { Vec::new() } else { links }
}

/// The pull requests every GitHub link in `text` names.
fn urls(text: &str) -> impl Iterator<Item = Link> + '_ {
    text.split("https://github.com/").skip(1).filter_map(at_url)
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
        ] {
            assert!(opens(run), "{run}");
        }
        for not in [r#"rg "gh pr create" docs"#, "echo gh pr create", "gh pr view 7", "grep -e 'gh pr create' x"] {
            assert!(!opens(not), "{not}");
        }
        let written = "cat > a.md <<'EOF'\ngh pr create\ngh pr view 7\nEOF\ngit add a.md";
        assert!(!opens(written) && named(written).is_empty());
        let body = "gh pr create --body \"$(cat <<'EOF'\nLike gh pr view 7\nEOF\n)\" && gh pr view 8";
        assert!(opens(body));
        assert_eq!(named(body), [link("", 8, false)]);
    }

    #[test]
    fn what_opening_printed_is_its_own_but_not_a_long_list() {
        let out = r#""branch set up\nhttps://github.com/O/r/pull/66\nhttps://github.com/O/r/pull/67\n""#;
        assert_eq!(opened(out), [link("o/r", 66, true), link("o/r", 67, true)]);
        let list: String = (1..=9).map(|n| format!("https://github.com/o/r/pull/{n}\n")).collect();
        assert!(opened(&list).is_empty());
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
        assert_eq!((links.len(), &links[0]), (MOST, &link("o/r", 7, true)));
    }
}
