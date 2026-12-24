//! A pull request's review threads as gh answers (`QUERY`), and where each is on the diff on
//! show. Every word is another's: untrusted, never in the state. Design: `docs/ai/editor/plan.md`.

use serde::{Deserialize, Serialize};

use crate::review::Row;

/// One page of a pull request's threads: `owner`, `name`, `number`, `first` and `after` are its
/// variables. The hunk once a thread: it runs from its top to the line, and may be long.
pub const QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$first:Int!,$after:String){\
repository(owner:$owner,name:$name){pullRequest(number:$number){headRefOid viewerDidAuthor title body \
reviewThreads(first:$first,after:$after){pageInfo{hasNextPage endCursor} \
nodes{id isResolved viewerCanResolve viewerCanUnresolve isOutdated path line startLine diffSide startDiffSide \
on:comments(first:1){nodes{diffHunk}} comments(first:50){totalCount nodes{author{login} body state}}}}}}}";

/// How many threads a page asks for, and the page after one longer than `prs::MAX_BYTES`.
pub const PAGES: [u32; 2] = [20, 4];
/// The most threads kept of a pull request.
pub const MAX_THREADS: usize = 500;
/// The most characters kept of a comment.
pub const MAX_BODY: usize = 8000;

/// The most characters kept of a description: GitHub's own limit.
pub const MAX_BRIEF: usize = 65_536;

/// The side of the diff a line is numbered on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    /// The old file's.
    Left,
    /// The new file's.
    Right,
}

/// A comment's first and last line, each with its side.
pub type Lines = [(Side, u32); 2];

/// One comment of a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// Its author's login; none: a deleted account.
    pub by: Option<String>,
    /// The user's, in a review not submitted yet.
    pub pending: bool,
    pub words: String,
}

/// A review thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// GitHub's id: what a reply names.
    pub id: String,
    /// The file, from the repository's top.
    pub path: String,
    pub resolved: bool,
    /// The user may resolve it, or reopen it once it is.
    pub turns: bool,
    /// Its first and last line, each with its side; none: outdated, or on the whole file.
    pub lines: Option<Lines>,
    pub said: Vec<Said>,
    /// Comments past the ones read.
    pub more: usize,
    /// Its last line's text, as it was commented on.
    pub quote: Option<String>,
}

/// One page of gh's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The commit the lines are numbered at.
    pub head: String,
    /// The user opened the pull request.
    pub mine: bool,
    /// Its title and description, as markdown.
    pub brief: String,
    pub threads: Vec<Thread>,
    /// Where the next page starts, if there is one.
    pub next: Option<String>,
}

mod wire {
    use serde::Deserialize;

    use super::Side;

    #[derive(Deserialize)]
    pub(super) struct Answer {
        pub(super) data: Data,
    }
    #[derive(Deserialize)]
    pub(super) struct Data {
        pub(super) repository: Repository,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Repository {
        pub(super) pull_request: PullRequest,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct PullRequest {
        pub(super) head_ref_oid: String,
        #[serde(default)]
        pub(super) viewer_did_author: bool,
        #[serde(default)]
        pub(super) title: String,
        #[serde(default)]
        pub(super) body: String,
        pub(super) review_threads: Threads,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Threads {
        pub(super) page_info: PageInfo,
        pub(super) nodes: Vec<Thread>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct PageInfo {
        pub(super) has_next_page: bool,
        pub(super) end_cursor: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Thread {
        pub(super) id: String,
        pub(super) is_resolved: bool,
        #[serde(default)]
        pub(super) viewer_can_resolve: bool,
        #[serde(default)]
        pub(super) viewer_can_unresolve: bool,
        pub(super) is_outdated: bool,
        pub(super) path: String,
        pub(super) line: Option<u32>,
        pub(super) start_line: Option<u32>,
        pub(super) diff_side: Side,
        pub(super) start_diff_side: Option<Side>,
        pub(super) on: On,
        pub(super) comments: Comments,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Comments {
        pub(super) total_count: usize,
        pub(super) nodes: Vec<Comment>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Comment {
        pub(super) author: Option<Author>,
        pub(super) body: String,
        pub(super) state: String,
    }
    #[derive(Deserialize)]
    pub(super) struct On {
        pub(super) nodes: Vec<Hunk>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(super) struct Hunk {
        pub(super) diff_hunk: String,
    }
    #[derive(Deserialize)]
    pub(super) struct Author {
        pub(super) login: String,
    }
}

/// gh's answer to `QUERY`.
pub fn parse(text: &str) -> Result<Page, String> {
    if text.len() > crate::prs::MAX_BYTES {
        return Err("gh's answer is too long".into());
    }
    // serde's own words could quote the answer.
    let answer: wire::Answer = serde_json::from_str(text).map_err(|_| "gh's answer does not read".to_string())?;
    let pr = answer.data.repository.pull_request;
    let brief = brief(&pr.title, &pr.body);
    let threads = pr.review_threads.nodes.into_iter().map(|t| Thread {
        lines: t.line.filter(|_| !t.is_outdated).map(|last| {
            let first = t.start_line.map_or((t.diff_side, last), |n| (t.start_diff_side.unwrap_or(t.diff_side), n));
            [first, (t.diff_side, last)]
        }),
        quote: t.on.nodes.first().and_then(|c| hunk_end(&c.diff_hunk)),
        more: t.comments.total_count.saturating_sub(t.comments.nodes.len()),
        said: t.comments.nodes.into_iter().map(said).collect(),
        id: t.id,
        path: t.path,
        resolved: t.is_resolved,
        turns: if t.is_resolved { t.viewer_can_unresolve } else { t.viewer_can_resolve },
    });
    let info = pr.review_threads.page_info;
    let next = info.end_cursor.filter(|_| info.has_next_page);
    Ok(Page { head: pr.head_ref_oid, mine: pr.viewer_did_author, brief, threads: threads.collect(), next })
}

/// A pull request's title and description as one page: a template's `<!-- comments -->` left out, as
/// GitHub hides them.
fn brief(title: &str, body: &str) -> String {
    let body = body.replace("\r\n", "\n");
    let (mut said, mut rest) = (String::new(), body.as_str());
    while let Some((before, after)) = rest.split_once("<!--") {
        // Never closed: it is no comment.
        let Some((_, after)) = after.split_once("-->") else { break };
        said.push_str(before);
        rest = after;
    }
    said.push_str(rest);
    let said = Some(said.trim()).filter(|said| !said.is_empty()).unwrap_or("No description.");
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::transcript::clean(&format!("# {title}\n\n{said}")).chars().take(MAX_BRIEF).collect()
}

/// Whether row `at` of a diff is in one of GitHub's hunks: at most 3 lines from a change.
pub fn near(all: &[Row], at: usize) -> bool {
    all.get(at.saturating_sub(3)..all.len().min(at + 4)).is_some_and(|rows| rows.iter().any(Row::changed))
}

/// The lines a comment on `rows` of a diff is posted on: the new side's, a removed one's the old.
/// None: not lines of one hunk, as GitHub asks (`near`). What an edited moved line was is no line of it.
pub fn spot(all: &[Row], [first, last]: [u32; 2]) -> Option<Lines> {
    if !(first as usize..=last as usize).all(|at| near(all, at)) {
        return None;
    }
    let on = |row: &Row| match row {
        Row::Line { old, new, .. } => new.map(|n| (Side::Right, n)).or(old.map(|n| (Side::Left, n))),
        Row::Hunk { .. } => None,
    };
    let lines: Vec<(Side, u32)> = (all.get(first as usize..=last as usize)?.iter())
        .filter(|row| !crate::moves::stood(row))
        .map(on)
        .collect::<Option<_>>()?;
    Some([*lines.first()?, *lines.last()?])
}

/// The text of a hunk's last line: GitHub ends it at the one commented on.
pub fn hunk_end(hunk: &str) -> Option<String> {
    let last = hunk.lines().rfind(|line| !line.starts_with('\\'))?;
    let last = last.trim_end_matches('\r');
    // An empty context line, as `review::parse` reads one.
    if last.is_empty() { Some(String::new()) } else { last.strip_prefix(['+', '-', ' ']).map(String::from) }
}

fn said(c: wire::Comment) -> Said {
    Said {
        by: c.author.map(|a| a.login),
        pending: c.state == "PENDING",
        words: crate::transcript::clean(&c.body.replace("\r\n", "\n")).chars().take(MAX_BODY).collect(),
    }
}

/// The rows of `rows` thread `thread` is on. None: outdated, a line the diff does not show, or one
/// with other text than was commented on.
/// The diff must end at the commit the threads were read at (`Page::head`).
pub fn place(thread: &Thread, rows: &[Row]) -> Option<[u32; 2]> {
    let at = rows_of(thread.lines?, rows)?;
    let same = |quote: &String| matches!(&rows[at[1] as usize], Row::Line { text, .. } if text == quote);
    thread.quote.as_ref().is_some_and(same).then_some(at)
}

/// The rows of `rows` that `lines` are.
pub fn rows_of([first, last]: Lines, rows: &[Row]) -> Option<[u32; 2]> {
    let row = |(side, line): (Side, u32)| {
        let on = |row: &Row| match (row, side) {
            (Row::Line { old, .. }, Side::Left) => *old == Some(line),
            (Row::Line { new, .. }, Side::Right) => *new == Some(line),
            (Row::Hunk { .. }, _) => false,
        };
        rows.iter().position(on).map(|at| at as u32)
    };
    let last = row(last)?;
    // GitHub's start may be stale, even past the end (seen: 584 to 512): or lines no hunk holds: then its last line alone.
    let held = |first: &u32| *first <= last && (*first..last).all(|at| near(rows, at as usize));
    let first = row(first).filter(held).unwrap_or(last);
    Some([first, last])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(line: &str, start: &str, side: &str, outdated: bool) -> String {
        let hunk = match (line, side) {
            ("2", "LEFT") => "@@ -1,3 +1,4 @@\\n one\\n-two",
            ("2", _) => "@@ -1,3 +1,4 @@\\n one\\n-two\\n+2",
            _ => "@@ -1,3 +1,4 @@\\n+2b\\n\\\\ No newline at end of file",
        };
        format!(
            r#"{{"id":"T1","isResolved":false,"isOutdated":{outdated},"path":"src/a.rs","line":{line},
            "startLine":{start},"diffSide":"{side}","startDiffSide":{},"on":{{"nodes":[{{"diffHunk":"{hunk}"}}]}},"comments":{{"totalCount":3,"nodes":[
            {{"author":{{"login":"ada"}},"body":"why?\r\nhere\u001b[31m","state":"SUBMITTED"}},
            {{"author":null,"body":"ok","state":"PENDING"}}]}}}}"#,
            if start == "null" { "null".into() } else { format!("\"{side}\"") }
        )
    }

    fn page(node: &str, more: bool) -> Page {
        let text = format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"abc","reviewThreads":{{
            "pageInfo":{{"hasNextPage":{more},"endCursor":"c1"}},"nodes":[{node}]}}}}}}}}}}"#
        );
        parse(&text).unwrap()
    }

    /// Old 1..3, new 1..4: line 2 changed to two.
    fn rows() -> Vec<Row> {
        crate::review::parse("diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,4 @@\n one\n-two\n+2\n+2b\n three\n")
            .rows
    }

    #[test]
    fn a_page_reads_its_threads_and_where_the_next_starts() {
        let read = page(&node("3", "2", "RIGHT", false), true);
        assert_eq!((read.head.as_str(), read.next.as_deref()), ("abc", Some("c1")));
        let t = &read.threads[0];
        assert_eq!((t.lines, t.more), (Some([(Side::Right, 2), (Side::Right, 3)]), 1));
        assert_eq!((t.said[0].by.as_deref(), t.said[0].words.as_str()), (Some("ada"), "why?\nhere"));
        assert_eq!((t.said[1].by.as_deref(), t.said[1].pending), (None, true));
        assert_eq!(page(&node("3", "null", "RIGHT", false), false).next, None);
        assert!(parse(r#"{"data":{"repository":null}}"#).is_err());
    }

    #[test]
    fn a_thread_is_placed_by_its_sides_line() {
        let at =
            |line, start, side, outdated| place(&page(&node(line, start, side, outdated), false).threads[0], &rows());
        let row = |text: &str| {
            let is = |row: &Row| matches!(row, Row::Line { text: t, .. } if t == text);
            rows().iter().position(is).unwrap() as u32
        };
        // Line 2 is another row on each side.
        assert_eq!(at("2", "null", "LEFT", false), Some([row("two"); 2]));
        assert_eq!(at("2", "null", "RIGHT", false), Some([row("2"); 2]));
        assert_eq!(at("3", "2", "RIGHT", false), Some([row("2"), row("2b")]));
        // A start past its end, or not in the diff: the last line alone.
        assert_eq!(at("2", "4", "RIGHT", false), Some([row("2"); 2]));
        assert_eq!(at("2", "90", "RIGHT", false), Some([row("2"); 2]));
        // The line has other text now: not where it was written.
        let mut other = page(&node("2", "null", "RIGHT", false), false).threads.remove(0);
        other.quote = Some("else".into());
        assert_eq!(place(&other, &rows()), None);
        // Nothing to know it by.
        other.quote = None;
        assert_eq!(place(&other, &rows()), None);
        // CRLF: the diff's rows have no `\r`.
        assert_eq!(hunk_end("@@ -1 +1 @@\n+a\r").as_deref(), Some("a"));
        assert_eq!(hunk_end("@@ -1 +1 @@\n+a\n\n").as_deref(), Some(""));
        assert_eq!(hunk_end(""), None);
        // Outdated, on the whole file, and past the diff: nowhere.
        assert_eq!(at("2", "null", "RIGHT", true), None);
        assert_eq!(at("null", "null", "RIGHT", false), None);
        assert_eq!(at("90", "null", "RIGHT", false), None);
    }

    #[test]
    fn a_comment_is_on_the_new_sides_lines_or_a_removed_ones_old_within_a_hunk() {
        let patch =
            crate::review::parse("@@ -1,3 +1,3 @@\n one\n-two\n+deux\n three\n@@ -20,1 +20,2 @@\n twenty\n+more\n");
        // Over the line it became, on neither side (`moves::mark`).
        let mut moved = patch.rows.clone();
        moved.insert(3, Row::Line { sign: crate::diff::Sign::Removed, old: None, new: None, text: "was".into() });
        assert_eq!(spot(&moved, [1, 4]), Some([(Side::Right, 1), (Side::Right, 2)]));
        assert_eq!(spot(&moved, [3, 3]), None);
        let on = |rows| spot(&patch.rows, rows);
        assert_eq!(on([1, 1]), Some([(Side::Right, 1); 2]));
        assert_eq!(on([2, 3]), Some([(Side::Left, 2), (Side::Right, 2)]));
        assert_eq!((on([0, 1]), on([4, 6]), on([7, 9])), (None, None, None));
    }

    #[test]
    fn a_brief_is_the_title_and_the_description_without_its_templates_comments() {
        assert_eq!(
            brief("Cap  the\nwaits", "<!-- why? -->\r\nTen seconds.\r\n<!-- a\nb -->Done"),
            "# Cap the waits\n\nTen seconds.\nDone"
        );
        assert_eq!(brief("t", " <!-- fill me in -->\n"), "# t\n\nNo description.");
        assert_eq!(brief("t", "a <!-- b"), "# t\n\na <!-- b", "one never closed is no comment");
    }
}
