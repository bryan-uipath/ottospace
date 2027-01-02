//! Reviewing a change: one file's patch, as `git diff` writes it, read into the
//! rows the viewer draws, and the steps between its hunks; and a checkout's change from its base,
//! the files in reading order. Pure: the shell runs git and draws; the model holds the hunks'
//! rows, never a line's text. Design: `docs/ai/review/plan.md`.

use serde::{Deserialize, Serialize};

use crate::diff::Sign;
use crate::explorer::{listable, natural};

/// The most rows a patch keeps: past them it is cut, and says so.
pub const MAX_ROWS: usize = 10_000;

/// A row of a file's diff as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A hunk's start: the unchanged lines folded before it (`⋯ 40 lines`), and its first line
    /// on each side.
    Hunk { skipped: u32, old: u32, new: u32 },
    /// A line, with its number on each side it is on.
    Line { sign: Sign, old: Option<u32>, new: Option<u32>, text: String },
}

impl Row {
    /// A line added or removed.
    pub fn changed(&self) -> bool {
        matches!(self, Row::Line { sign: Sign::Added | Sign::Removed, .. })
    }
}

/// One file's patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patch {
    pub rows: Vec<Row>,
    /// Git says it differs, as bytes: no lines.
    pub binary: bool,
    /// Renamed from this path (`rename from`).
    pub from: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// More than `MAX_ROWS`: the rest not kept.
    pub cut: bool,
    /// The file is removed.
    pub gone: bool,
    /// Its file's parts by its rows, as it is and as it was: the shell's to find (`outline`).
    pub outline: std::sync::Arc<[crate::outline::Outline; 2]>,
    /// The commit it ends at, where its read asked for one.
    pub head: Option<String>,
    /// The code in it that only moved, by its rows (`moves::mark`).
    pub moved: Vec<crate::moves::Moved>,
    /// The whole stack's: each row's pull request (`layers::owners`); empty: of one alone.
    pub owners: Vec<Option<u32>>,
    /// And the file's change in each step of it (`layers::places`).
    pub layers: Vec<crate::layers::Layer>,
}

/// The fewest unchanged rows worth folding into one.
const MIN_FOLD: u32 = 4;

impl Patch {
    /// One line a row, a hunk's start an empty one.
    pub fn text(&self) -> String {
        let text = |row: &Row| match row {
            Row::Line { text, .. } => text.clone(),
            Row::Hunk { .. } => String::new(),
        };
        self.rows.iter().map(text).collect::<Vec<_>>().join("\n")
    }

    /// The first row of each change (lines added or removed in a row), in order: what `]c` and `[c`
    /// step between.
    pub fn hunks(&self) -> Vec<u32> {
        let starts = |n: &usize| self.rows[*n].changed() && !n.checked_sub(1).is_some_and(|n| self.rows[n].changed());
        (0..self.rows.len()).filter(starts).map(|n| n as u32).collect()
    }

    /// The last row of each change of `hunks`.
    pub fn ends(&self) -> Vec<u32> {
        let ends = |n: &usize| self.rows[*n].changed() && !self.rows.get(n + 1).is_some_and(Row::changed);
        (0..self.rows.len()).filter(ends).map(|n| n as u32).collect()
    }

    /// Its stretches of unchanged rows long enough to fold, first and last row: all but the
    /// `CONTEXT` rows beside a change.
    pub fn stretches(&self) -> Vec<[u32; 2]> {
        let (context, end) = (crate::viewer::CONTEXT, self.rows.len() as u32);
        let mut at = 0;
        let runs = self.rows.chunk_by(|a, b| a.changed() == b.changed()).map(|run| {
            let [first, next] = [at, at + run.len() as u32];
            at = next;
            let first = if first == 0 { 0 } else { first + context };
            let next = if next == end { end } else { next.saturating_sub(context) };
            (!run[0].changed() && next >= first + MIN_FOLD).then(|| [first, next - 1])
        });
        runs.flatten().collect()
    }

    /// Read with every line of the file, one hunk from its first: no row says where it starts.
    pub fn whole(mut self) -> Self {
        let starts = self.rows.iter().filter(|row| matches!(row, Row::Hunk { .. })).count();
        if starts == 1 && matches!(self.rows[0], Row::Hunk { skipped: 0, .. }) {
            self.rows.remove(0);
        }
        self
    }
}

/// `git diff`'s output for one file: its headers (rename, binary), then each hunk's lines. A
/// second file's `diff --git` ends it; `\ No newline at end of file` is no row.
pub fn parse(text: &str) -> Patch {
    let mut patch = Patch::default();
    let (mut old, mut new, mut next_new, mut files, mut in_hunk) = (0u32, 0u32, 1u32, 0, false);
    for line in text.lines() {
        if line.starts_with("diff --git ") {
            files += 1;
            if files > 1 {
                break;
            }
            continue;
        }
        if let Some((from_old, from_new, len_new)) = hunk_header(line) {
            in_hunk = true;
            // A hunk that adds nothing on the new side names the line before it.
            let first = if len_new == 0 { from_new + 1 } else { from_new };
            let skipped = first.saturating_sub(next_new);
            (old, new) = (from_old.max(1), first.max(1));
            if !push(&mut patch, Row::Hunk { skipped, old, new }) {
                break;
            }
            continue;
        }
        if !in_hunk {
            if let Some(path) = line.strip_prefix("rename from ") {
                patch.from = Some(path.to_string());
            } else if line.starts_with("deleted file mode ") {
                patch.gone = true;
            } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
                patch.binary = true;
            }
            continue;
        }
        let (sign, rest) = match line.as_bytes().first() {
            Some(b' ') => (Sign::Context, &line[1..]),
            Some(b'-') => (Sign::Removed, &line[1..]),
            Some(b'+') => (Sign::Added, &line[1..]),
            // An empty context line, as some tools write it.
            None => (Sign::Context, ""),
            _ => continue,
        };
        let row = match sign {
            Sign::Removed => {
                old += 1;
                Row::Line { sign, old: Some(old - 1), new: None, text: rest.to_string() }
            }
            Sign::Added => {
                new += 1;
                Row::Line { sign, old: None, new: Some(new - 1), text: rest.to_string() }
            }
            _ => {
                (old, new) = (old + 1, new + 1);
                Row::Line { sign, old: Some(old - 1), new: Some(new - 1), text: rest.to_string() }
            }
        };
        next_new = new;
        // Counted as kept: a cut patch's counts are of the rows it shows.
        let counts = match sign {
            Sign::Added => (1, 0),
            Sign::Removed => (0, 1),
            _ => (0, 0),
        };
        if !push(&mut patch, row) {
            break;
        }
        (patch.added, patch.removed) = (patch.added + counts.0, patch.removed + counts.1);
    }
    patch
}

/// `git diff`'s output for many files: each one's path (a removed file's, as it was) and its patch. One
/// with no line changed, or whose path git had to quote, is left out.
pub fn parse_all(text: &str) -> Vec<(String, Patch)> {
    let file = |of: &str| {
        let named = |start: &str| {
            let line = of.lines().take_while(|line| !line.starts_with("@@ ")).find_map(|line| line.strip_prefix(start));
            // A path with a space ends with a tab.
            line.map(|path| path.trim_end_matches('\t').to_string())
        };
        Some((named("+++ b/").or_else(|| named("--- a/"))?, parse(of)))
    };
    // Only a file's header starts so: a hunk's line has its sign first.
    text.split("\ndiff --git ").filter_map(file).collect()
}

/// Kept if there is room; else the patch is cut.
fn push(patch: &mut Patch, row: Row) -> bool {
    if patch.rows.len() >= MAX_ROWS {
        patch.cut = true;
        return false;
    }
    patch.rows.push(row);
    true
}

/// `@@ -12,3 +14,5 @@ fn name`: the old side's first line, the new side's first line and its
/// length (1 when it is not written).
fn hunk_header(line: &str) -> Option<(u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let start = |range: &str| range.split(',').next()?.parse::<u32>().ok();
    let len = |range: &str| range.split_once(',').map_or(Some(1), |(_, len)| len.parse::<u32>().ok());
    Some((start(old)?, start(new)?, len(new)?))
}

/// Where `rows` of a file's whole diff are in `few`, the same diff without its changes of white
/// space. `None`: any of them is left out. A removed line is only ever itself; an added one may read
/// as unchanged there.
pub fn within(whole: &[Row], [first, last]: [u32; 2], few: &[Row]) -> Option<[u32; 2]> {
    let same = |row: &Row, other: &Row| match (row, other) {
        (Row::Line { sign, new, text, .. }, Row::Line { sign: to, new: now, text: said, .. }) => {
            row == other || (*sign == Sign::Added && *to == Sign::Context && new == now && text == said)
        }
        _ => row == other,
    };
    let at = |row: u32| {
        let row = whole.get(row as usize)?;
        few.iter().position(|other| same(row, other)).map(|at| at as u32)
    };
    let to = [at(first)?, at(last)?];
    let (was, now) = (whole.get(first as usize..=last as usize)?, few.get(to[0] as usize..=to[1] as usize)?);
    // A hunk's start inside may count its lines otherwise.
    let kept =
        |(row, other): (&Row, &Row)| same(row, other) || matches!((row, other), (Row::Hunk { .. }, Row::Hunk { .. }));
    (was.len() == now.len() && was.iter().zip(now).all(kept)).then_some(to)
}

/// The hunk `]c` (`forward`) or `[c` goes to from row `top`: the next one below it, or the last
/// one above it. `None`: there is none that way.
pub fn step(hunks: &[u32], top: u32, forward: bool) -> Option<u32> {
    if forward { hunks.iter().copied().find(|at| *at > top) } else { hunks.iter().rev().copied().find(|at| *at < top) }
}

/// The most files of a change kept: past them it is cut, and says so.
pub const MAX_FILES: usize = 5000;

/// What a change did to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Added,
    Modified,
    Removed,
    Renamed,
}

impl Status {
    /// As git's: its row's letter in a list.
    pub fn letter(self) -> &'static str {
        match self {
            Status::Added => "A",
            Status::Modified => "M",
            Status::Removed => "D",
            Status::Renamed => "R",
        }
    }

    /// Its colour in the city's changes layer: added green, modified (and renamed) blue, removed
    /// red. Amber is "needs you", never a change; apart from the roof caps' and the tasks' colours.
    pub fn colour(self) -> u32 {
        match self {
            Status::Added => ADDED,
            Status::Modified | Status::Renamed => MODIFIED,
            Status::Removed => REMOVED,
        }
    }

    /// Which kind a closed folder glows in, or a merged dot shows (`lod::Dot`), over others under it:
    /// added, then modified, then the rest.
    pub fn strength(self) -> u8 {
        match self {
            Status::Added => 3,
            Status::Modified => 2,
            Status::Renamed => 1,
            Status::Removed => 0,
        }
    }
}

/// Whether `colour` is one of the changes layer's: a closed folder glowing in it is no lit file.
pub fn change_colour(colour: u32) -> bool {
    [ADDED, MODIFIED, REMOVED].contains(&colour)
}

/// The changes layer's colours (`Status::colour`).
const ADDED: u32 = 0x4dff8a;
const MODIFIED: u32 = 0x00e5ff;
const REMOVED: u32 = 0xef4444;

/// Each block's change in a city of `atlas` (by its place's id, the path from the checkout's
/// top): a building of a changed file, its kind; else none. A removed file has no building.
pub fn block_changes(
    atlas: &crate::atlas::Atlas,
    blocks: &[crate::scene::Block],
    changes: &[File],
) -> Vec<Option<Status>> {
    let by_path: std::collections::HashMap<&str, Status> =
        changes.iter().map(|f| (f.path.as_str(), f.status)).collect();
    let of = |b: &crate::scene::Block| {
        let place = atlas.places.get(b.place?).filter(|p| !p.group)?;
        // A file that shares a folder's name has `/` at the end of its id (`atlas::repo`).
        by_path.get(place.id.strip_suffix('/').unwrap_or(&place.id)).copied()
    };
    blocks.iter().map(of).collect()
}

/// A file of a checkout's change from its base, as `git diff --raw --numstat -z` says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// From the checkout's top (a removed file's old path).
    pub path: String,
    /// A rename's old path.
    pub from: Option<String>,
    pub status: Status,
    pub added: u32,
    pub removed: u32,
    /// Git says it differs as bytes: no lines counted.
    pub binary: bool,
    /// Non-merge commits touching this path in the comparison range. Zero when unavailable.
    #[serde(default)]
    pub commits: u32,
    /// Git's raw record of it (modes, both sides' blob ids, status) and its old path: another once the
    /// change is. What the user's tick is of (`changes::Done`).
    #[serde(default)]
    pub seen: String,
    /// Removed from git alone (`git rm --cached`): the file is still there.
    #[serde(default)]
    pub kept: bool,
}

impl File {
    /// What became of the file as a whole, where its lines do not say it: deleted, or renamed from where (that
    /// path cut to `max` letters).
    pub fn fate(&self, max: usize) -> Option<String> {
        match (self.status, &self.from) {
            (Status::Removed, _) if self.kept => Some("Git no longer tracks this file".into()),
            (Status::Removed, _) => Some("This file was deleted".into()),
            (Status::Renamed, Some(from)) => Some(format!("Renamed from {}", crate::changes::short_path(from, max))),
            _ => None,
        }
    }

    /// Side and height fractions. Count replacements once and keep tiny edits visible.
    pub fn inset(&self, lines: u32, levels: usize) -> (f32, f32) {
        let changed = self.added.max(self.removed);
        let larger = lines.saturating_add(self.removed.saturating_sub(self.added));
        let side = match self.status {
            Status::Added => 1.,
            _ if self.binary || changed == 0 || larger == 0 => 0.25,
            _ => (changed as f32 / larger as f32).sqrt().clamp(0.15, 1.),
        };
        (side, (self.commits.max(1) as f32 / levels.max(1) as f32).min(1.))
    }
}

/// `git diff --raw --numstat -z`: each file's raw record (`:modes shas STATUS\0path\0`, a rename's
/// or copy's two paths), then its counts (`added\tremoved\tpath\0`, a rename's `\0from\0to\0`).
/// A path that is not plain parts is dropped; past `MAX_FILES` the change is cut (`true`).
pub fn parse_change(out: &str) -> (Vec<File>, bool) {
    let mut files: Vec<File> = Vec::new();
    let mut counts: std::collections::HashMap<&str, (u32, u32, bool)> = Default::default();
    let mut parts = out.split('\0');
    while let Some(part) = parts.next() {
        if let Some(raw) = part.strip_prefix(':') {
            let letter = raw.rsplit(' ').next().and_then(|s| s.chars().next());
            let Some(first) = parts.next() else { break };
            let (path, from) = match letter {
                Some('R' | 'C') => (parts.next().unwrap_or_default(), Some(first)),
                _ => (first, None),
            };
            let status = match letter {
                Some('A' | 'C') => Status::Added,
                Some('D') => Status::Removed,
                Some('R') => Status::Renamed,
                _ => Status::Modified,
            };
            let from = from.filter(|_| status == Status::Renamed).map(str::to_string);
            let seen = format!("{raw} {}", from.as_deref().unwrap_or_default());
            files.push(File {
                path: path.to_string(),
                from,
                status,
                added: 0,
                removed: 0,
                commits: 0,
                seen,
                binary: false,
                kept: false,
            });
        } else if let [added, removed, path] = part.splitn(3, '\t').collect::<Vec<_>>()[..] {
            // A rename's paths follow, its new one last.
            let path = if path.is_empty() { parts.nth(1).unwrap_or_default() } else { path };
            let binary = added == "-";
            counts.insert(path, (added.parse().unwrap_or(0), removed.parse().unwrap_or(0), binary));
        }
    }
    let plain = |path: &str| !path.is_empty() && path.split('/').all(listable);
    files.retain(|file| plain(&file.path) && file.from.as_deref().is_none_or(plain));
    for file in &mut files {
        if let Some((added, removed, binary)) = counts.get(file.path.as_str()) {
            (file.added, file.removed, file.binary) = (*added, *removed, *binary);
        }
    }
    let cut = files.len() > MAX_FILES;
    files.truncate(MAX_FILES);
    (files, cut)
}

/// A commit of a change, with what it alone changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub id: String,
    pub parent: String,
    pub subject: String,
    /// When, in milliseconds since 1970.
    pub at: u64,
    /// Each one's `seen` names the commit: a tick is of its change there alone.
    pub files: Vec<File>,
    /// It has more than are kept.
    pub cut: bool,
    /// In the whole stack, the pull request it is of (`commit_prs`); none: of none of them.
    pub pr: Option<u32>,
    /// Who made it, and its message under the subject: of the history alone (`parse_history`).
    pub by: String,
    pub body: String,
}

/// A commit as the history says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told<'a> {
    pub title: &'a str,
    /// The `area` of `feat(area): title`.
    pub area: Option<&'a str>,
    /// The pull request it came by: `title (#12)`, or `Merge pull request #12 from …`, its title the message's first line.
    pub pr: Option<u32>,
}

/// What a semantic subject starts with (Conventional Commits).
const TYPES: [&str; 12] =
    ["feat", "fix", "perf", "refactor", "test", "docs", "ci", "build", "chore", "style", "revert", "deps"];

impl Commit {
    pub fn told(&self) -> Told<'_> {
        let merged = self.subject.strip_prefix("Merge pull request #").and_then(|rest| rest.split_once(' '));
        if let Some(pr) = merged.and_then(|(n, _)| n.parse().ok()) {
            let said = self.body.lines().map(str::trim).find(|line| !line.is_empty());
            let (title, area) = semantic(said.unwrap_or(&self.subject));
            return Told { title, area, pr: Some(pr) };
        }
        let squashed = self.subject.strip_suffix(')').and_then(|rest| rest.rsplit_once(" (#"));
        let squashed = squashed.and_then(|(title, n)| Some((title, n.parse().ok()?)));
        let (subject, pr) = squashed.map_or((self.subject.as_str(), None), |(title, n)| (title, Some(n)));
        let (title, area) = semantic(subject);
        Told { title, area, pr }
    }

    /// Its page, as markdown: its title, whose it is, and its message.
    pub(crate) fn page(&self) -> String {
        let told = self.told();
        let title = crate::spoken::one_line(told.title);
        let by = (!self.by.is_empty()).then(|| self.by.clone());
        let facts: Vec<String> =
            told.pr.map(|n| format!("#{n}")).into_iter().chain(told.area.map(String::from)).chain(by).collect();
        let said = if self.body.trim().is_empty() { "No description." } else { self.body.trim() };
        crate::transcript::clean(&format!("# {title}\n\n{}\n\n{said}", facts.join(" · ")))
    }
}

/// `feat(area)!: title` in its parts; anything else is a title.
fn semantic(subject: &str) -> (&str, Option<&str>) {
    let Some((head, title)) = subject.split_once(": ").filter(|(_, title)| !title.trim().is_empty()) else {
        return (subject, None);
    };
    let head = head.strip_suffix('!').unwrap_or(head);
    let (kind, area) = match head.strip_suffix(')').and_then(|head| head.split_once('(')) {
        Some((kind, area)) => (kind, Some(area)),
        None => (head, None),
    };
    if TYPES.contains(&kind) { (title.trim(), area) } else { (subject, None) }
}

/// How `git log` is to say a change's commits for `parse_commits`, with `--raw --numstat -z`.
pub const COMMITS_FORMAT: &str = "--format=%x01%H%x00%P%x00%ct%x00%s";

/// Those commits, as git orders them; `true`: some of it is not what git says so, and they are not all. One with
/// no parent, or a merge's two, is left out. Read field by field: a subject or a path may hold any mark of ours.
pub fn parse_commits(out: &str) -> (Vec<Commit>, bool) {
    parse_log(out, false)
}

/// `COMMITS_FORMAT` with who made each and its message, for `parse_history`.
pub const HISTORY_FORMAT: &str = "--format=%x01%H%x00%P%x00%ct%x00%s%x00%an%x00%b";

/// The same of a branch's history: a merge is there, as what it brought to its first parent.
pub fn parse_history(out: &str) -> (Vec<Commit>, bool) {
    parse_log(out, true)
}

/// Git's own name for a tree with nothing in it, in every SHA-1 repository: a first commit's parent here.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// The most kept of a message.
const MAX_BODY: usize = 16_384;

fn parse_log(out: &str, history: bool) -> (Vec<Commit>, bool) {
    let parts: Vec<&str> = out.split('\0').collect();
    let (mut commits, mut at) = (Vec::new(), 0);
    while at < parts.len() && !(at + 1 == parts.len() && parts[at].is_empty()) {
        let [id, parent, time, subject] = parts[at..].first_chunk().copied().unwrap_or_default();
        let Some(id) = id.strip_prefix('\x01').filter(|id| commit_id(id)) else { return (commits, true) };
        let words = |n: usize| parts.get(at + n).copied().filter(|_| history).unwrap_or_default();
        let (by, body) = (crate::spoken::one_line(words(4)), words(5).chars().take(MAX_BODY).collect());
        let parent = match parent.split(' ').next() {
            Some("") if history => EMPTY_TREE,
            Some(first) if history => first,
            _ => parent,
        };
        let from = at + if history { 6 } else { 4 };
        at = from;
        // Each file's record and its paths, then each one's counts: a rename's has two paths.
        while let Some(part) = parts.get(at) {
            let raw = part.trim_start_matches('\n').strip_prefix(':').and_then(|raw| raw.rsplit(' ').next());
            at += match raw {
                Some(status) if status.starts_with(['R', 'C']) => 3,
                Some(_) => 2,
                None if part.starts_with('\x01') || !part.contains('\t') => break,
                None if part.ends_with('\t') => 3,
                None => 1,
            };
        }
        let files = parts[from.min(parts.len())..at.min(parts.len())].join("\0");
        let (mut files, cut) = parse_change(files.trim_start_matches('\n'));
        files.iter_mut().for_each(|file| file.seen = format!("{id} {}", file.seen));
        let subject = subject.chars().filter(|c| !c.is_control()).take(200).collect();
        if commit_id(parent) {
            let at = time.parse::<u64>().unwrap_or(0).saturating_mul(1000);
            commits.push(Commit { id: id.into(), parent: parent.into(), subject, at, files, cut, pr: None, by, body });
        }
    }
    (commits, false)
}

/// Each commit's pull request in a stack of `layers` (`Base::layers`): the lowest that has it, as each one over it
/// has it too. `parents`: `git rev-list --parents` of all of theirs, merges with them.
pub fn commit_prs<'a>(parents: &'a str, layers: &'a [(u32, String)]) -> std::collections::HashMap<&'a str, u32> {
    let commits: std::collections::HashMap<&str, &str> =
        parents.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut prs = std::collections::HashMap::new();
    for (number, head) in layers {
        let mut next = vec![head.as_str()];
        while let Some(id) = next.pop() {
            if let Some(parents) = commits.get(id).filter(|_| !prs.contains_key(id)) {
                prs.insert(id, *number);
                next.extend(parents.split(' '));
            }
        }
    }
    prs
}

/// Lock files, snapshots and other files a tool writes: last in the list, folded.
pub(crate) fn generated(path: &str) -> bool {
    const NAMES: &[&str] = &[
        "Cargo.lock",
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lockb",
        "Gemfile.lock",
        "poetry.lock",
        "uv.lock",
        "Pipfile.lock",
        "composer.lock",
        "go.sum",
        "flake.lock",
        "Podfile.lock",
        "Package.resolved",
    ];
    let name = path.rsplit('/').next().unwrap_or(path);
    NAMES.contains(&name)
        || [".snap", ".lock", ".lock.json", ".min.js", ".min.css", ".pb.go", "_pb2.py"]
            .iter()
            .any(|end| name.ends_with(end))
        || name.contains(".generated.")
        || path.split('/').any(|part| part == "__snapshots__")
}

/// Folders that hold tests: a test in one is of the code in the folder above.
const TEST_DIRS: &[&str] = &["tests", "test", "__tests__", "spec", "specs"];

/// A file's folder and its name without its extension: `("src", "user.service")` of
/// `src/user.service.ts`.
fn split(path: &str) -> (&str, &str) {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    (dir, name.rsplit_once('.').map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem }))
}

/// The folder and stem of the code a test is of, if `path` is a test: `src/store_test.rs`,
/// `src/store.test.ts`, `src/__tests__/store.ts`, `test_store.py` are all `("src", "store")`'s.
fn tested(path: &str) -> Option<(String, String)> {
    let (dir, stem) = split(path);
    let ends = [".test", ".spec", "_test", "_tests", "_spec", "Test", "Tests", "Spec"];
    let bare = (ends.iter().find_map(|end| stem.strip_suffix(end)))
        .or_else(|| stem.strip_prefix("test_"))
        .filter(|bare| !bare.is_empty());
    let (parent, last) = dir.rsplit_once('/').unwrap_or(("", dir));
    let in_tests = TEST_DIRS.contains(&last);
    if !(bare.is_some() || in_tests) {
        return None;
    }
    let dir = if in_tests { parent } else { dir };
    Some((dir.to_string(), bare.unwrap_or(stem).to_string()))
}

/// The files in reading order: groups by folder (`""` the top first, then by name), each with
/// its biggest change first and a test right after the code it tests (wherever it is); then the
/// generated files, by path. Indices into `files`.
pub(crate) fn order<F: std::borrow::Borrow<File>>(files: &[F]) -> (Vec<(String, Vec<usize>)>, Vec<usize>) {
    use std::collections::HashMap;
    let files: Vec<&File> = files.iter().map(|file| file.borrow()).collect();
    let (mut made, mut code): (Vec<usize>, Vec<usize>) = (0..files.len()).partition(|at| generated(&files[*at].path));
    made.sort_by(|a, b| natural(&files[*a].path, &files[*b].path));
    let size = |at: &usize| files[*at].added + files[*at].removed;
    code.sort_by(|a, b| size(b).cmp(&size(a)).then_with(|| natural(&files[*a].path, &files[*b].path)));
    // Each test whose code is in the change goes after it: the code by folder and stem, once.
    let tests: Vec<Option<(String, String)>> = code.iter().map(|at| tested(&files[*at].path)).collect();
    let mut subjects: HashMap<(&str, &str), usize> = HashMap::new();
    for (at, test) in code.iter().zip(&tests) {
        if test.is_none() {
            subjects.entry(split(&files[*at].path)).or_insert(*at);
        }
    }
    let mut after: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut placed = vec![false; files.len()];
    for (at, test) in code.iter().zip(&tests) {
        if let Some(of) = test.as_ref().and_then(|(dir, stem)| subjects.get(&(dir.as_str(), stem.as_str()))) {
            after.entry(*of).or_default().push(*at);
            placed[*at] = true;
        }
    }
    let (mut groups, mut by_dir): (Vec<(String, Vec<usize>)>, HashMap<&str, usize>) = Default::default();
    for at in code.iter().copied().filter(|at| !placed[*at]) {
        let dir = split(&files[at].path).0;
        let group = *by_dir.entry(dir).or_insert_with(|| {
            groups.push((dir.to_string(), Vec::new()));
            groups.len() - 1
        });
        groups[group].1.push(at);
        groups[group].1.extend(after.get(&at).into_iter().flatten());
    }
    groups.sort_by(|(a, _), (b, _)| (!a.is_empty()).cmp(&!b.is_empty()).then_with(|| natural(a, b)));
    (groups, made)
}

/// A base name from a pull request, as `git check-ref-format --branch` takes one: no control
/// character, space or `~^:?*[\`, no `..` or `@{`, not `@`, no empty part, none starting with `.`
/// or ending `.lock`, not ending with `.`; and never starting with `-` (an option).
pub fn ref_name(name: &str) -> bool {
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    let bad = |c: char| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c);
    !name.is_empty()
        && name.len() <= 255
        && name != "@"
        && !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.chars().any(bad)
        && name.split('/').all(part)
}

/// Where Fetch stack keeps what it fetched: refs of ours, never `origin/*`.
pub const OURS: &str = "refs/ottospace/stack/";

/// A pull request's commit and branch as a ref of ours; its branch in it for `base_name`.
pub fn ours_pr(oid: &str, branch: &str) -> String {
    // `tip`: git holds no `a` beside an `a/b`.
    format!("{OURS}{oid}/{branch}/tip")
}

/// Where the branch under a stack was when last fetched. Its change is read from `ours_pr` of that commit: a base's
/// name is another once its commit is.
pub fn ours_root(branch: &str) -> String {
    format!("{OURS}root/{branch}/tip")
}

/// The commit and branch of a ref of ours (`ours_pr`).
pub(crate) fn ours_of(base: &str) -> Option<(&str, &str)> {
    base.strip_prefix(OURS)?.strip_suffix("/tip")?.split_once('/').filter(|(oid, _)| commit_id(oid))
}

/// The branch a ref of ours is of.
pub(crate) fn ours_branch(base: &str) -> Option<&str> {
    ours_of(base).map(|(_, branch)| branch)
}

/// Whether git may be asked for `base` by that name: a branch, or a ref of ours of one (longer than a branch may be).
pub fn base_ref(base: &str) -> bool {
    ref_name(base_name(base))
}

/// A base as it is said: one of ours by its branch.
pub fn base_name(base: &str) -> &str {
    ours_branch(base).unwrap_or(base)
}

/// The refs a change is read from, in turn, the first git has: the pull request's base (as
/// fetched, then as a local branch), then the default branch.
pub fn bases(pr_base: Option<&str>) -> Vec<String> {
    let pr = pr_base.filter(|name| ref_name(name)).map(|name| [format!("origin/{name}"), name.to_string()]);
    let default = ["origin/HEAD", "origin/main", "origin/master", "main", "master"].map(String::from);
    pr.into_iter().flatten().chain(default).fold(Vec::new(), |mut all, base| {
        if !all.contains(&base) {
            all.push(base);
        }
        all
    })
}

/// `Base::base`s that are no merge base's: what is staged (the index from `HEAD`, `git diff --cached`)
/// and what is not (the working tree from the index, `git diff`). Never a ref's name (`:`).
pub const STAGED: &str = ":staged";
pub const UNSTAGED: &str = ":unstaged";
/// A conflicted file's: the working tree from `HEAD` (`git diff HEAD`), markers and all.
pub const CONFLICTED: &str = ":conflicted";
/// A file's whole uncommitted change, staged or not, untracked too: the working tree from `HEAD`.
pub const UNCOMMITTED: &str = ":uncommitted";
/// A routine's file from its text as the user armed it: the copy kept under `Base::from`, its hash.
pub const ARMED: &str = ":armed";
/// The Changes section's pick of the last commit: no ref's name (`~`), read as one.
pub const LAST_COMMIT: &str = "HEAD~1";
/// A review's first page, not a diff: its pull request's description, `Base::from` its record once read.
pub const BRIEF: &str = ":brief";
/// What that page is called.
pub const BRIEF_NAME: &str = "The brief";

/// Where a diff view's change starts: a checkout's merge base with `base`, to its `HEAD`; or
/// `STAGED`, `UNSTAGED`, `CONFLICTED`, `UNCOMMITTED`, `ARMED`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    pub root: String,
    pub base: String,
    /// A rename's old path: its diff is read across both, as a rename. `ARMED`: the armed text's hash.
    pub from: Option<String>,
    /// Another pull request's commit (`commit_id`) the change ends at, not checked out; none: `HEAD`.
    pub head: Option<String>,
    /// The whole stack's: each pull request's number and commit, the bottom one first. Empty: of one alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<(u32, String)>,
}

/// The base a change to another commit `head` is read from: the last commit's is `head`'s parent.
pub fn moved_base(base: &str, head: &str) -> String {
    if base == LAST_COMMIT { format!("{head}~1") } else { base.to_string() }
}

impl Base {
    /// A review's brief, not a diff.
    pub fn is_brief(&self) -> bool {
        self.base == BRIEF
    }

    /// A checkout's change from a branch or the last commit: not a local file's, a brief, or a pinned pair of commits.
    pub(crate) fn is_change(&self) -> bool {
        self.base == LAST_COMMIT || (base_ref(&self.base) && !commit_id(&self.base))
    }
}

/// A full commit id (`git rev-parse` of a pull request's head): what a change may end at besides `HEAD`.
pub fn commit_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A review list's change: being read, read (from `base`), no base git has, not read, or
/// waiting for Repos to list the checkout.
#[derive(Clone, Debug, PartialEq)]
pub enum Listing {
    Reading,
    Read { files: Vec<File>, base: String, cut: bool },
    NoBase,
    Unread,
    Unlisted,
}

/// What the list's cursor is on: the brief, a file, by path, or the folded generated files' row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Brief,
    File(String),
    Generated,
}

/// One row of the list as drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// Its pull request's description, the first page to read.
    Brief,
    /// A folder's heading (`""` is the checkout's top: none drawn).
    Folder(String),
    /// A file, by index into the listing's files; `away`: a test placed by its code, out of its folder.
    File { at: usize, away: bool },
    /// The generated files, folded or open.
    Generated { count: usize, open: bool },
}

/// A checkout's change from its base, read once for its review lists and its city.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub listing: Listing,
    /// The bases last asked for: an answer for others is stale. `pr`: the first two, after any of ours, are its
    /// pull request's base.
    pub asked: Vec<String>,
    pub pr: bool,
    /// The commit it ends at (`Base::head`); none: `HEAD`.
    pub head: Option<String>,
    /// The whole stack's (`Base::layers`).
    pub layers: Vec<(u32, String)>,
    /// Counts its asks: the shell reads it again for each (`changes` is what it reads, by pull,
    /// as the city's files are).
    pub asking: u64,
    /// The checkout's uncommitted files, one a path, once read for the code view; `true`: more than are kept.
    pub local: Option<(Vec<File>, bool)>,
    /// The commit checked out, as last read; the one `listing` was read at until another is seen.
    pub(crate) local_head: Option<String>,
    /// Another commit is checked out since `listing` was read: it is being read again.
    pub(crate) moved: bool,
    /// The ask (`asking`) `listing` answers.
    pub(crate) listed_of: Option<u64>,
    /// Its commits, the newest first, once read for the code view; `true`: more than are kept.
    pub commits: Option<(Vec<Commit>, bool)>,
    /// Each one's pull request is known (`Commit::pr`): of the whole stack, all of it on this Mac.
    pub commits_by_pr: bool,
    /// The ask (`asking`) they were read for: another, and they are read again.
    pub(crate) commits_of: Option<u64>,
    /// What the code view's city lights: `files`, and `local` with them.
    pub(crate) lit: Vec<File>,
}

impl Default for Change {
    fn default() -> Self {
        Change {
            listing: Listing::Unlisted,
            asked: Vec::new(),
            pr: false,
            head: None,
            layers: Vec::new(),
            asking: 0,
            local: None,
            local_head: None,
            moved: false,
            listed_of: None,
            commits: None,
            commits_by_pr: false,
            commits_of: None,
            lit: Vec::new(),
        }
    }
}

impl Change {
    /// `head` is checked out now: another than was read before, and the change is asked again.
    pub(crate) fn checked_out(&mut self, head: Option<String>) {
        // Read at a commit git could not say: at another than this, for all we know.
        let read = self.listed_of.is_some() && self.head.is_none();
        let known = read || self.local.is_some() || self.local_head.is_some();
        if known && self.local_head != head {
            // With no base there is nothing to read again.
            self.moved = !self.asked.is_empty();
            self.asked.clear();
        }
        self.local_head = head;
    }

    /// Its files were read.
    pub(crate) fn list(&mut self, listing: Listing) {
        (self.listing, self.listed_of, self.moved) = (listing, Some(self.asking), false);
        self.commits.take_if(|_| !matches!(self.listing, Listing::Read { .. }));
        self.relight();
    }

    /// Whether it was read from its pull request's base, not a fallback.
    pub fn from_pr(&self) -> bool {
        let Listing::Read { base, .. } = &self.listing else { return false };
        let theirs = |b: &&String| ours_branch(b).is_none();
        self.pr && (ours_branch(base).is_some() || self.asked.iter().filter(theirs).take(2).any(|b| b == base))
    }

    pub fn files(&self) -> &[File] {
        match &self.listing {
            Listing::Read { files, .. } => files,
            _ => &[],
        }
    }

    /// Not committed yet; none of another pull request's change: they are on what is checked out.
    pub fn local_files(&self) -> &[File] {
        self.local.as_ref().filter(|_| self.head.is_none()).map_or(&[], |(files, _)| files)
    }

    /// `lit` again, after either half changed: a file in both once, its lines added up, its `seen` both.
    pub(crate) fn relight(&mut self) {
        let mut lit = self.files().to_vec();
        let at: std::collections::HashMap<String, usize> =
            lit.iter().enumerate().map(|(at, file)| (file.path.clone(), at)).collect();
        for file in self.local_files() {
            let Some(both) = at.get(&file.path).map(|at| &mut lit[*at]) else {
                lit.push(file.clone());
                continue;
            };
            both.added = both.added.saturating_add(file.added);
            both.removed = both.removed.saturating_add(file.removed);
            both.seen = format!("{}\n{}", both.seen, file.seen);
            // New on the branch, it still is.
            if both.status != Status::Added || file.status == Status::Removed {
                both.status = file.status;
            }
        }
        self.lit = lit;
    }

    /// What `file`'s diff is read from: this change's `base`, at the commit it ends at.
    pub(crate) fn base_of(&self, root: &str, base: &str, file: &File) -> Base {
        let (head, layers) = (self.head.clone(), self.layers.clone());
        Base { root: root.into(), base: base.into(), from: file.from.clone(), head, layers }
    }
}

/// What was on show of a file's changes in a diff from the list, while it is as `of` (`File::seen`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub of: String,
    pub changes: Vec<[u32; 2]>,
    pub rows: std::collections::BTreeSet<u32>,
}

impl Seen {
    /// `rows` were on show at rest, the file as `of` and its changes `changes`: others than before, from none seen.
    pub(crate) fn rest(&mut self, of: String, changes: Vec<[u32; 2]>, rows: Vec<u32>) {
        if self.of != of || self.changes != changes {
            *self = Seen { of, changes, rows: Default::default() };
        }
        self.rows.extend(rows);
    }

    /// Which changes were on show, every row of each, in one view or over several.
    pub fn whole(&self) -> Vec<bool> {
        let all = |[first, last]: &[u32; 2]| self.rows.range(first..=last).count() as u32 == last - first + 1;
        self.changes.iter().map(all).collect()
    }
}

/// A file of a review list, or its brief, as a page to read.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Its row in the list.
    pub row: usize,
    pub pick: Pick,
    /// The lines it changes.
    pub size: u32,
    pub done: bool,
    /// Each of its changes, whether it was on show; none: its diff was not open yet.
    pub seen: Vec<bool>,
}

/// The brief's piece of the progress bar is as wide as a change of this many lines.
const BRIEF_SIZE: u32 = 20;

impl Page {
    pub(crate) fn brief(row: usize, done: bool) -> Self {
        Page { row, pick: Pick::Brief, size: BRIEF_SIZE, done, seen: Vec::new() }
    }

    pub(crate) fn file(row: usize, file: &File, done: bool, seen: Option<&Seen>) -> Self {
        Page {
            row,
            pick: Pick::File(file.path.clone()),
            size: file.added.saturating_add(file.removed).max(1),
            done,
            seen: seen.map(Seen::whole).unwrap_or_default(),
        }
    }

    /// Its file's path, or what the brief is called.
    pub fn name(&self) -> &str {
        match &self.pick {
            Pick::File(path) => path,
            _ => BRIEF_NAME,
        }
    }

    /// How many of its changes were on show.
    pub fn seen(&self) -> usize {
        self.seen.iter().filter(|seen| **seen).count()
    }
}

/// A review list's state, by pane (`Kind::Review`): its checkout's change, shared, and its own
/// cursor and ticks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    pub change: std::sync::Arc<Change>,
    pub selected: Option<Pick>,
    /// The generated files shown.
    pub open: bool,
    /// `]` or `[` typed, waiting for `f`: `true` for `]`.
    pub bracket: Option<bool>,
    /// `g` typed, waiting for `t`.
    pub after_g: bool,
    /// By path, what was on show of each file's changes.
    pub seen: std::collections::BTreeMap<String, Seen>,
    /// Its checkout has a pull request: its description is the first row.
    pub brief: bool,
    /// The user moved its cursor, opened a row or marked one: the cursor is theirs.
    pub touched: bool,
    /// Its agent's tour of the change, if any.
    pub tour: crate::model::tour::Tour,
}

impl Review {
    pub fn files(&self) -> &[File] {
        self.change.files()
    }

    /// The rows, in reading order (`order`).
    pub fn rows(&self) -> Vec<Entry> {
        let files = self.files();
        let (groups, made) = order(files);
        let mut rows = Vec::new();
        rows.extend((self.brief && !files.is_empty()).then_some(Entry::Brief));
        for (dir, ats) in groups {
            if !dir.is_empty() {
                rows.push(Entry::Folder(dir.clone()));
            }
            rows.extend(ats.into_iter().map(|at| Entry::File { at, away: split(&files[at].path).0 != dir }));
        }
        if !made.is_empty() {
            rows.push(Entry::Generated { count: made.len(), open: self.open });
            if self.open {
                rows.extend(made.into_iter().map(|at| Entry::File { at, away: true }));
            }
        }
        rows
    }

    /// What row `row` picks: none for a folder's heading.
    pub fn pick(&self, row: &Entry) -> Option<Pick> {
        match row {
            Entry::Brief => Some(Pick::Brief),
            Entry::Folder(_) => None,
            Entry::File { at, .. } => Some(Pick::File(self.files().get(*at)?.path.clone())),
            Entry::Generated { .. } => Some(Pick::Generated),
        }
    }

    /// The selected row's place among `rows`.
    pub fn selected_at(&self, rows: &[Entry]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        rows.iter().position(|row| self.pick(row).as_ref() == Some(selected))
    }

    /// The next row (`forward`) or the previous one from the selected one (none selected: the
    /// first or the last), headings skipped; `files`: the next page to read. `None`: none that way.
    pub fn step(&self, forward: bool, files: bool) -> Option<Pick> {
        self.step_from(self.selected.as_ref(), forward, files)
    }

    pub(crate) fn step_from(&self, from: Option<&Pick>, forward: bool, files: bool) -> Option<Pick> {
        let rows = self.rows();
        let picks: Vec<Pick> = rows.iter().filter_map(|row| self.pick(row)).collect();
        let at = from.and_then(|s| picks.iter().position(|p| p == s));
        let wanted = |pick: &&Pick| !files || **pick != Pick::Generated;
        let found = match (at, forward) {
            (Some(at), true) => picks[at + 1..].iter().find(wanted),
            (Some(at), false) => picks[..at].iter().rev().find(wanted),
            (None, true) => picks.iter().find(wanted),
            (None, false) => picks.iter().rev().find(wanted),
        };
        found.cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDIT: &str = "diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -3,3 +3,4 @@ fn one() {
 a
-b
+B
+c
 d
@@ -20,2 +21,2 @@
 x
-y
+Y
";

    fn line(row: &Row) -> Option<(Sign, Option<u32>, Option<u32>, &str)> {
        match row {
            Row::Line { sign, old, new, text } => Some((*sign, *old, *new, text.as_str())),
            Row::Hunk { .. } => None,
        }
    }

    /// Each hunk a row with the unchanged lines folded before it; each line numbered on its sides.
    #[test]
    fn a_patch_is_rows_numbered_on_each_side_and_folded_between_hunks() {
        let patch = parse(EDIT);
        assert_eq!((patch.added, patch.removed, patch.binary, patch.cut), (3, 2, false, false));
        assert_eq!(patch.rows[0], Row::Hunk { skipped: 2, old: 3, new: 3 });
        assert_eq!(line(&patch.rows[1]), Some((Sign::Context, Some(3), Some(3), "a")));
        assert_eq!(line(&patch.rows[2]), Some((Sign::Removed, Some(4), None, "b")));
        assert_eq!(line(&patch.rows[3]), Some((Sign::Added, None, Some(4), "B")));
        assert_eq!(line(&patch.rows[5]), Some((Sign::Context, Some(5), Some(6), "d")));
        // Lines 7 to 20 of the new side are unchanged: folded.
        assert_eq!(patch.rows[6], Row::Hunk { skipped: 14, old: 20, new: 21 });
        assert_eq!(patch.hunks(), [2, 8], "the first row of each change");
        assert_eq!(patch.clone().whole(), patch, "two hunks: not the whole file");
        let whole = parse("@@ -1,2 +1,2 @@\n a\n-b\n+B\n").whole();
        assert_eq!((whole.rows.len(), whole.hunks()), (3, vec![1]));
    }

    /// `]c` goes to the next hunk below the top, `[c` to the last one above; none past the ends.
    #[test]
    fn rows_are_found_without_white_space_only_as_the_same_lines() {
        // Line 2 indented, 5 changed; a brace like the indented one is added as 6.
        let whole = parse("@@ -1,5 +1,6 @@\n a\n-}\n+  }\n c\n d\n-e\n+E\n+  }\n").rows;
        let few = parse("@@ -1,5 +1,6 @@\n a\n   }\n c\n d\n-e\n+E\n+  }\n").rows;
        assert_eq!(within(&whole, [3, 3], &few), Some([2, 2]), "added there, unchanged here");
        assert_eq!(within(&whole, [2, 2], &few), None, "its old self is left out");
        assert_eq!(within(&whole, [8, 8], &few), Some([7, 7]), "the other brace is itself");
        assert_eq!(within(&whole, [3, 7], &few), Some([2, 6]));
        // Its hunk left out: not the brace that reads the same.
        let far = parse("@@ -4,2 +4,3 @@\n d\n-e\n+E\n+  }\n").rows;
        assert_eq!((within(&whole, [3, 3], &far), within(&whole, [3, 7], &far)), (None, None));
    }

    #[test]
    fn unchanged_stretches_keep_three_rows_beside_each_change() {
        let same = |n: usize| " a\n".repeat(n);
        let of = |a, b, c| parse(&format!("@@ -1,99 +1,99 @@\n{}+x\n{}-y\n{}", same(a), same(b), same(c))).whole();
        assert_eq!(of(7, 10, 8).stretches(), [[0, 3], [11, 14], [22, 26]]);
        assert!(of(6, 9, 6).stretches().is_empty(), "too few rows to fold");
        assert_eq!(parse(&format!("@@ -1,9 +1,9 @@\n{}", same(9))).whole().stretches(), [[0, 8]]);
    }

    #[test]
    fn the_hunk_steps_go_down_and_up_and_stop_at_the_ends() {
        let hunks = [0, 6, 30];
        assert_eq!((step(&hunks, 0, true), step(&hunks, 6, true), step(&hunks, 30, true)), (Some(6), Some(30), None));
        assert_eq!((step(&hunks, 10, false), step(&hunks, 6, false), step(&hunks, 0, false)), (Some(6), Some(0), None));
        assert_eq!(step(&[], 0, true), None);
    }

    /// A rename says where from; a binary file has no rows; "no newline" is no row; a new file's
    /// hunk starts at its first line; a whole file removed numbers only the old side.
    #[test]
    fn renames_binaries_new_and_removed_files_and_the_no_newline_mark() {
        let renamed = "diff --git a/old.rs b/new.rs\nsimilarity index 90%\nrename from old.rs\nrename to new.rs\n@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n";
        let patch = parse(renamed);
        assert_eq!((patch.from.as_deref(), patch.rows.len(), patch.added), (Some("old.rs"), 3, 1));
        assert_eq!(patch.rows[0], Row::Hunk { skipped: 0, old: 1, new: 1 });
        let binary = parse("diff --git a/a.png b/a.png\nindex 1..2 100644\nBinary files a/a.png and b/a.png differ\n");
        assert!(binary.binary && binary.rows.is_empty());
        let added = parse(
            "diff --git a/n.rs b/n.rs\nnew file mode 100644\n--- /dev/null\n+++ b/n.rs\n@@ -0,0 +1,2 @@\n+x\n+y\n",
        );
        assert_eq!(added.rows[0], Row::Hunk { skipped: 0, old: 1, new: 1 });
        assert_eq!(line(&added.rows[2]), Some((Sign::Added, None, Some(2), "y")));
        let gone = parse("diff --git a/g.rs b/g.rs\ndeleted file mode 100644\n@@ -1,2 +0,0 @@\n-x\n-y\n");
        assert!(gone.gone && !parse("diff --git a/g.rs b/g.rs\n@@ -1 +0,0 @@\n-deleted file mode 1\n").gone);
        assert_eq!((gone.removed, line(&gone.rows[2])), (2, Some((Sign::Removed, Some(2), None, "y"))));
    }

    /// A second file ends the patch; past `MAX_ROWS` it is cut; text that is no patch is none.
    #[test]
    fn one_file_only_within_its_cap_and_nothing_from_no_patch() {
        let two = format!("{EDIT}diff --git a/b.rs b/b.rs\n@@ -1 +1 @@\n-p\n+q\n");
        assert_eq!(parse(&two).rows.len(), parse(EDIT).rows.len());
        let huge = format!("diff --git a/a b/a\n@@ -1 +1,{n} @@\n{}", "+x\n".repeat(MAX_ROWS + 5), n = MAX_ROWS + 5);
        let cut = parse(&huge);
        assert_eq!((cut.rows.len(), cut.cut, cut.added), (MAX_ROWS, true, MAX_ROWS as u32 - 1), "the rows it keeps");
        assert_eq!(parse("not a patch\n+looks like one\n"), Patch::default());
        assert_eq!((hunk_header("@@ -a +2 @@"), hunk_header("@@ -1 +2,x @@")), (None, None));
    }

    fn file(path: &str, size: u32) -> File {
        File {
            path: path.into(),
            from: None,
            status: Status::Modified,
            added: size,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        }
    }

    #[test]
    fn a_change_occupies_its_share_of_the_floor_and_the_newest_levels() {
        let mut f = file("a", 25);
        f.removed = 25;
        f.commits = 2;
        let (width, height) = f.inset(100, 8);
        assert_eq!((width, height), (0.5, 0.25));
        f.added = 0;
        assert_eq!(f.inset(75, 8), (0.5, 0.25));
        f.status = Status::Added;
        assert_eq!(f.inset(0, 0), (1., 1.));
    }

    /// Raw records give each file's status (a rename its old path), counts give its lines; a
    /// binary file has none; a path that is not plain is dropped.
    #[test]
    fn a_change_is_each_files_status_and_counts() {
        let out = ":000000 100644 0000000 bdc955b A\0bin.dat\0:100644 000000 587be6b 0000000 D\0del.txt\0\
:100644 100644 975fbec 2795c87 M\0mod.txt\0:100644 100644 0fdf397 f9d9a01 R085\0old.txt\0new.txt\0\
:100644 100644 1 2 M\0../out\0-\t-\tbin.dat\x000\t1\tdel.txt\x002\t3\tmod.txt\x001\t0\t\0old.txt\0new.txt\0";
        let (files, cut) = parse_change(out);
        let said: Vec<(&str, Status, u32, u32, bool)> =
            files.iter().map(|f| (f.path.as_str(), f.status, f.added, f.removed, f.binary)).collect();
        assert_eq!(
            said,
            [
                ("bin.dat", Status::Added, 0, 0, true),
                ("del.txt", Status::Removed, 0, 1, false),
                ("mod.txt", Status::Modified, 2, 3, false),
                ("new.txt", Status::Renamed, 1, 0, false),
            ]
        );
        assert_eq!((files[3].from.as_deref(), cut), (Some("old.txt"), false));
        let fates: Vec<Option<String>> = files.iter().map(|file| file.fate(80)).collect();
        let says = |text: &str| Some(text.to_string());
        assert_eq!(fates, [None, says("This file was deleted"), None, says("Renamed from old.txt")]);
        assert_eq!(parse_change(""), (vec![], false));
    }

    /// By folder, the top first; the biggest change first in each; a test right after its code,
    /// even from a tests folder; lock files and snapshots last, by path.
    #[test]
    fn the_reading_order_groups_by_folder_tests_beside_their_code_generated_last() {
        let files = [
            file("Cargo.lock", 900),
            file("src/small.rs", 2),
            file("src/store.rs", 40),
            file("src/__tests__/store.ts", 1),
            file("src/store_test.rs", 5),
            file("README.md", 3),
            file("docs/a.md", 1),
            file("src/__snapshots__/x.snap", 50),
            file("lib/orphan_test.go", 9),
        ];
        let (groups, made) = order(&files);
        let named = |ats: &[usize]| ats.iter().map(|at| files[*at].path.as_str()).collect::<Vec<_>>();
        let dirs: Vec<&str> = groups.iter().map(|(dir, _)| dir.as_str()).collect();
        assert_eq!(dirs, ["", "docs", "lib", "src"]);
        assert_eq!(
            named(&groups[3].1),
            ["src/store.rs", "src/store_test.rs", "src/__tests__/store.ts", "src/small.rs"]
        );
        assert_eq!(
            named(&groups[2].1),
            ["lib/orphan_test.go"],
            "a test with no code in the change stays in its folder"
        );
        assert_eq!(named(&made), ["Cargo.lock", "src/__snapshots__/x.snap"]);
    }

    #[test]
    fn a_test_names_the_code_it_tests() {
        let of = |path: &str| tested(path).map(|(dir, stem)| format!("{dir}:{stem}"));
        assert_eq!(of("src/store.test.ts").as_deref(), Some("src:store"));
        assert_eq!(of("app/test_store.py").as_deref(), Some("app:store"));
        assert_eq!(of("tests/e2e.rs").as_deref(), Some(":e2e"));
        assert_eq!(of("src/FooTest.java").as_deref(), Some("src:Foo"));
        // A compound name keeps its middle: the service's test, not the controller's.
        assert_eq!(of("src/user.service.test.ts").as_deref(), Some("src:user.service"));
        assert_eq!((of("src/store.rs"), of("src/contest.rs")), (None, None));
    }

    /// A pull request's base is tried as fetched, then local, then the default branch; a name
    /// git would refuse, or that could be an option, is never tried.
    #[test]
    fn bases_are_the_pull_requests_then_the_default_branchs_and_only_plain_names() {
        assert_eq!(bases(Some("develop"))[..3], ["origin/develop", "develop", "origin/HEAD"]);
        assert_eq!(bases(Some("main")).iter().filter(|b| *b == "main").count(), 1);
        for bad in ["-x", "a..b", "a b", ".hidden", "x.lock", "a//b", "a/", "@{1}", "", "@", "a:b", "x."] {
            assert!(!ref_name(bad), "{bad:?}");
            assert_eq!(bases(Some(bad))[0], "origin/HEAD");
        }
        assert!(ref_name("release/1.2") && ref_name("feature_x") && ref_name("release+2026"));
    }

    /// The rows: the top's files with no heading, a heading a folder, the generated folded to one
    /// row until opened; steps skip headings, and `]f` the fold.
    #[test]
    fn a_reviews_rows_and_steps() {
        let files = vec![file("a.rs", 1), file("src/b.rs", 5), file("src/b_test.rs", 1), file("Cargo.lock", 9)];
        let mut review = Review {
            change: std::sync::Arc::new(Change {
                listing: Listing::Read { files, base: "main".into(), cut: false },
                ..Change::default()
            }),
            ..Review::default()
        };
        let rows = review.rows();
        assert_eq!(rows.len(), 5);
        assert_eq!((&rows[1], &rows[4]), (&Entry::Folder("src".into()), &Entry::Generated { count: 1, open: false }));
        assert_eq!(review.step(true, false), Some(Pick::File("a.rs".into())));
        review.selected = Some(Pick::File("a.rs".into()));
        assert_eq!(review.step(true, false), Some(Pick::File("src/b.rs".into())), "the heading is skipped");
        review.selected = Some(Pick::File("src/b_test.rs".into()));
        assert_eq!((review.step(true, false), review.step(true, true)), (Some(Pick::Generated), None));
        review.open = true;
        assert_eq!(review.step(true, true), Some(Pick::File("Cargo.lock".into())));
        // From the fold's own row, `]f` goes on to the file after it, not back to the first.
        review.selected = Some(Pick::Generated);
        assert_eq!(
            (review.step(true, true), review.step(false, true)),
            (Some(Pick::File("Cargo.lock".into())), Some(Pick::File("src/b_test.rs".into())))
        );
        assert_eq!(review.selected_at(&review.rows()), Some(4));
    }

    /// The layer's colours stay apart from the roof caps', the tasks' and amber ("needs you").
    #[test]
    fn the_changes_colours_are_apart_from_the_caps_tasks_and_amber() {
        use crate::city_kinds::FileKind;
        let apart = |a: u32, b: u32| {
            let ch = |c: u32, s: u32| ((c >> s) & 0xff) as i32;
            [16, 8, 0].iter().map(|s| (ch(a, *s) - ch(b, *s)).abs()).sum::<i32>() > 90
        };
        let caps =
            [FileKind::Code, FileKind::Test, FileKind::Docs, FileKind::Config, FileKind::Data].map(FileKind::colour);
        let hex = |token| crate::theme::Theme::DARK.hex(token);
        let others: Vec<u32> =
            caps.into_iter().chain(crate::theme::IDENTITY.map(hex)).chain([hex(crate::theme::NEEDS_YOU)]).collect();
        for ours in [ADDED, MODIFIED, REMOVED] {
            assert!(others.iter().all(|o| apart(ours, *o)), "{ours:06x}");
        }
        assert_eq!(Status::Renamed.colour(), Status::Modified.colour());
    }

    /// main › #1 (a, b) › #2 (c, with b's branch merged in again as m) › d, not pushed. #1 has e since, that #2 lacks.
    #[test]
    fn a_commit_is_of_the_lowest_pull_request_that_has_it() {
        let layers = [(1, "e".to_string()), (2, "m".to_string())];
        let prs = commit_prs("d m\nm c b\nc a\ne b\nb a\na base\n", &layers);
        let of = |id: &str| prs.get(id).copied();
        assert_eq!(
            ["a", "b", "e", "c", "m", "d", "base"].map(of),
            [Some(1), Some(1), Some(1), Some(2), Some(2), None, None]
        );
    }

    /// No subject and no path passes for a commit, or hides one.
    #[test]
    fn a_history_has_its_merges_whose_it_is_and_what_it_says() {
        let id = |c: &str| c.repeat(40);
        let head = |of: &str, parents: &str, subject: &str, body: &str| {
            format!("\x01{}\0{parents}\0{}\0{subject}\0Ann\0{body}\0", id(of), 9)
        };
        let change = format!("\n:100644 100644 {} {} M\0a.rs\0", id("1"), id("2")) + "2\t1\ta.rs\0";
        let merge = head(
            "a",
            &format!("{} {}", id("b"), id("c")),
            "Merge pull request #12 from x/y",
            "feat(ui): Rows\n\nWhy\t.\n",
        );
        let out = merge + &change + &head("b", &id("d"), "fix!: a (b) (#9)", "") + &head("d", "", "First", "");
        let (commits, short) = parse_history(&out);
        assert!(!short && commits.len() == 3 && commits[2].parent == EMPTY_TREE);
        assert_eq!((commits[0].parent.as_str(), commits[0].files.len()), (id("b").as_str(), 1));
        assert_eq!(commits[0].told(), Told { title: "Rows", area: Some("ui"), pr: Some(12) });
        assert_eq!(commits[1].told(), Told { title: "a (b)", area: None, pr: Some(9) });
        assert!(commits[0].page().starts_with("# Rows\n\n#12 · ui · Ann\n\nfeat(ui)"));
        let plain = Commit { subject: "Note: keep it".into(), ..commits[1].clone() };
        assert_eq!(plain.told(), Told { title: "Note: keep it", area: None, pr: None });
    }

    #[test]
    fn commits_are_read_field_by_field() {
        let id = |c: &str| c.repeat(40);
        let head = |c: &str, parent: &str, says: &str| format!("\x01{}\0{}\05\0{says}\0", id(c), id(parent));
        let raw = |status: &str, path: &str| format!(":100644 100644 {} {} {status}\0{path}\0", id("1"), id("2"));
        let fake = format!("\x01{}", id("9"));
        let out = [
            head("a", "b", &fake),
            head("b", "c", "Move\u{7}"),
            format!("\n{}{}", raw("R100", "old\0new"), raw("M", "\x01x")),
            "3\t1\t\0old\0new\00\t0\t\x01x\0".to_string(),
            head("c", "d", "Last"),
        ];
        let (commits, short) = parse_commits(&out.concat());
        let says: Vec<_> = commits.iter().map(|c| (c.id.clone(), c.subject.as_str(), c.files.len())).collect();
        assert_eq!(says, [(id("a"), &fake[1..], 0), (id("b"), "Move", 1), (id("c"), "Last", 0)]);
        assert_eq!((commits[1].files[0].added, commits[1].at, short), (3, 5000, false));
        assert_eq!(parse_commits(""), (Vec::new(), false));
        let (commits, short) = parse_commits(&(head("a", "b", "One") + "what is this\0"));
        assert!(commits.len() == 1 && short);
    }
}
