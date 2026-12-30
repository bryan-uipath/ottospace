//! Go to (⌘P): one list of places (workspaces, checkouts, tasks), then a file in a place's
//! folder. Ranked by the command palette's scorer (`commands::score`). The model builds the
//! places and acts on a choice (`model/goto.rs`); this is the list and its ranking.

use crate::commands::{hits, letters, lowered, score};
use crate::compose::lower;
use crate::pr_links::Link;
use crate::tasks::{Group, TaskId};
use crate::workbook::WorkbookId;

/// The files listed at most: the best this many of a query's matches.
pub const MOST_ROWS: usize = 200;
/// The places listed at most.
pub const MOST_PLACES: usize = 50;
/// A query longer than this is matched as typed, in one piece, not letter by letter: the scorer's
/// cost grows with the query times the path, and a pasted path over 50,000 files would stall.
const MOST_SCORED: usize = 32;
/// Recent files kept, newest first.
pub const MOST_RECENT: usize = 50;
/// A name longer than this is a sentence: letters scattered through one match nearly anything.
const FUZZY_NAME: usize = 60;
/// The characters searched of what a row does not show: a whole prompt.
const MOST_SAID: usize = 2 * crate::tasks::MAX_PROMPT;
/// The characters of a reason shown.
const REASON: usize = 160;
/// The characters a reason shows before its match.
const BEFORE: usize = 36;

/// Where a row goes: as its section's own row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Workspace(WorkbookId),
    /// A listed repository's own folder or one of its worktrees, by path.
    Checkout(String),
    Task(TaskId),
}

/// What a place is found by besides its name and detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// Its state's heading: "Needs you". Its row's mark says it.
    State,
    /// `#project`.
    Project,
    Branch,
    /// Its worktree's folder, which its label may not name.
    Folder,
    /// What one of its panes shows: a web page's address, a file, an app's window.
    Open,
    /// The words it was filed with.
    Prompt,
    /// A pull request of its own: `#12 Fix login · draft`.
    Pr,
    /// One its agent's commands only named: found by its number alone.
    NamedPr,
}

impl What {
    /// What the line under a row it was found by says. None: the row shows it already.
    fn label(self) -> Option<&'static str> {
        match self {
            What::State => None,
            What::Project => Some("project"),
            What::Branch => Some("branch"),
            What::Folder => Some("folder"),
            What::Open => Some("open"),
            What::Prompt => Some("prompt"),
            What::Pr => Some("PR"),
            What::NamedPr => Some("works with"),
        }
    }

    fn tier(self) -> Tier {
        match self {
            What::State | What::Project | What::Branch | What::Folder | What::Pr => Tier::Where,
            What::NamedPr => Tier::NamedPr,
            What::Open => Tier::Open,
            What::Prompt => Tier::Prompt,
        }
    }
}

/// How a word was found, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    Id,
    /// The number of a pull request of its own.
    Pr,
    Name,
    Where,
    NamedPr,
    Open,
    Prompt,
    /// Its letters in order, apart, in the name.
    Letters,
}

/// Words a place is found by, on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub what: What,
    pub text: String,
    /// `text` lowercased a char for a char.
    lower: Vec<char>,
}

impl Said {
    pub fn new(what: What, text: &str) -> Said {
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MOST_SAID).collect();
        Said { what, lower: lower(&text), text }
    }

    /// The number a pull request's words start with.
    fn number(&self) -> Option<u32> {
        self.text.strip_prefix('#')?.split(' ').next()?.parse().ok()
    }

    /// Matched from a word's start alone: a few letters are inside some word of most prompts.
    fn starts(&self) -> bool {
        matches!(self.what, What::State | What::Prompt | What::Pr)
    }

    fn has(&self, word: &[char]) -> bool {
        // A pull request's number is found whole, by its link (`PlaceRow::by`): here its title and state alone.
        let from = if self.what == What::Pr { self.lower.iter().position(|c| *c == ' ') } else { Some(0) };
        self.what != What::NamedPr
            && from.is_some_and(|from| places_of(&self.lower[from..], word, self.starts()).next().is_some())
    }
}

/// A place as listed: its name, a muted detail (a folder; a task's repository and worktree), and
/// the folder its files come from, if it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceRow {
    pub place: Place,
    pub name: String,
    pub detail: String,
    pub folder: Option<String>,
    /// The place on show: not listed until something is typed; a file opens there without going anywhere.
    pub current: bool,
    /// A task's state, and when it last did something (ms).
    pub state: Option<Group>,
    pub at: Option<u64>,
    pub said: Vec<Said>,
    /// A task's pull requests, each with its words (`What::Pr`, `What::NamedPr`).
    pub prs: Vec<(Link, Said)>,
}

impl PlaceRow {
    pub(crate) fn id(&self) -> Option<TaskId> {
        if let Place::Task(id) = self.place { Some(id) } else { None }
    }

    /// A task done or dismissed: ↵ looks at it, ⌘↵ takes it up again.
    pub fn past(&self) -> bool {
        self.state == Some(Group::Done)
    }

    /// The newest pull request of its own, and how many more it has: a stack's.
    pub fn pr(&self) -> Option<(u32, usize)> {
        let own = || self.prs.iter().filter(|(link, _)| link.own);
        Some((own().map(|(link, _)| link.number).max()?, own().count() - 1))
    }

    /// The words `word` found it by at `tier`.
    fn by(&self, tier: Tier, word: &[char]) -> Option<&Said> {
        if matches!(tier, Tier::Pr | Tier::NamedPr) {
            let word: String = word.iter().collect();
            let (typed, name) = pr_typed(&word)?;
            // `app#7`: its repository's name, where its link says one.
            let named =
                |link: &Link| name.zip(link.repo.as_deref()).is_none_or(|(n, r)| r.rsplit('/').next() == Some(n));
            let is = |link: &Link| link.own == (tier == Tier::Pr) && link.same(&typed) && named(link);
            return self.prs.iter().find(|(link, _)| is(link)).map(|(_, said)| said);
        }
        let prs = self.prs.iter().map(|(_, said)| said);
        self.said.iter().chain(prs).find(|said| said.what.tier() == tier && said.has(word))
    }

    /// How well `words` find it, all of them, each anywhere: the worst word's tier, then the sum.
    fn found(&self, words: &[Vec<char>]) -> Option<(Tier, i64)> {
        let (name, detail) = (lower(&self.name), lower(&self.detail));
        let each = words.iter().map(|word| self.word(word, &name, &detail));
        each.collect::<Option<Vec<_>>>()?.into_iter().reduce(|a, b| (a.0.max(b.0), a.1 + b.1))
    }

    fn word(&self, word: &[char], name: &[char], detail: &[char]) -> Option<(Tier, i64)> {
        let typed: String = word.iter().collect();
        if self.id().is_some_and(|id| typed.trim_start_matches('#') == id.to_string()) {
            return Some((Tier::Id, 0));
        }
        if self.by(Tier::Pr, word).is_some() {
            return Some((Tier::Pr, 0));
        }
        if let Some(at) = places_of(name, word, false).next() {
            // The whole name, its start, a word's start, inside a word.
            let start = at == 0 || !name[at - 1].is_alphanumeric();
            return Some((Tier::Name, if at == 0 { 2 + i64::from(name.len() == word.len()) } else { start.into() }));
        }
        if places_of(detail, word, false).next().is_some() {
            return Some((Tier::Where, 0));
        }
        let tiers = [Tier::Where, Tier::NamedPr, Tier::Open, Tier::Prompt];
        if let Some(tier) = tiers.into_iter().find(|tier| self.by(*tier, word).is_some()) {
            return Some((tier, 0));
        }
        let short = word.len() <= MOST_SCORED && name.len() <= FUZZY_NAME;
        short.then(|| score(word, &self.name)).flatten().map(|score| (Tier::Letters, score))
    }

    /// Why `query` found it, for its row: the letters lit, and the words that did it, if the row
    /// does not show them.
    pub fn lit(&self, query: &str) -> Lit {
        let words = words(query);
        let (name, detail) = (lower(&self.name), lower(&self.detail));
        let mut lit = Lit::default();
        let mut hidden: Option<(Tier, &Said, &[char])> = None;
        for word in &words {
            let Some((tier, _)) = self.word(word, &name, &detail) else { return Lit::default() };
            match tier {
                Tier::Id => {}
                Tier::Letters => lit.name.extend(hits(word, &self.name).map(|(_, at)| at).unwrap_or_default()),
                _ => {
                    lit.name.extend(chars_of(&name, word, false));
                    lit.detail.extend(chars_of(&detail, word, false));
                }
            }
            let by = self.by(tier, word);
            // The number its row says; its words say more only with a title.
            let shown = tier == Tier::Pr && by.is_some_and(|by| self.pr().is_some_and(|(n, _)| by.number() == Some(n)));
            lit.pr |= shown;
            let by = by.filter(|by| !shown || by.text.contains(' '));
            // The word hardest to see is the one explained.
            if let Some(by) = by.filter(|by| by.what.label().is_some() && hidden.is_none_or(|(was, ..)| was < tier))
                && places_of(&detail, word, false).next().is_none()
            {
                hidden = Some((tier, by, word));
            }
        }
        lit.why = hidden.and_then(|(_, said, word)| Some(reason(said.what.label()?, said, word, &words)));
        for hits in [&mut lit.name, &mut lit.detail] {
            hits.sort_unstable();
            hits.dedup();
        }
        lit
    }
}

/// What `PlaceRow::lit` says: chars (indices, ascending) of the name and the detail.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lit {
    pub name: Vec<usize>,
    pub detail: Vec<usize>,
    /// The number of the pull request the row says (`PlaceRow::pr`).
    pub pr: bool,
    pub why: Option<Why>,
}

/// The words a row was found by, about their match: `prompt  …after a token refresh`.
#[derive(Clone, Debug, PartialEq)]
pub struct Why {
    pub label: &'static str,
    pub text: String,
    pub hits: Vec<usize>,
}

/// The pull request a typed word names: its link pasted, `owner/name#7`, `7`; or `app#7`, with that name.
fn pr_typed(word: &str) -> Option<(Link, Option<&str>)> {
    let short = || word.rsplit_once('#').and_then(|(name, number)| Some((Link::parse(number)?, Some(name))));
    Link::parse(word).map(|link| (link, None)).or_else(short)
}

/// `said` cut about `word`, with each of `words` in it lit.
fn reason(label: &'static str, said: &Said, word: &[char], words: &[Vec<char>]) -> Why {
    let mut hits: Vec<usize> = words.iter().flat_map(|word| chars_of(&said.lower, word, said.starts())).collect();
    hits.sort_unstable();
    hits.dedup();
    let first = places_of(&said.lower, word, said.starts()).next().unwrap_or(0);
    // Cut at a word's start before the match, if it is far in.
    let from = first
        .checked_sub(BEFORE)
        .map_or(0, |at| (at..first).find(|at| *at == 0 || said.lower[at - 1] == ' ').unwrap_or(at));
    let cut = usize::from(from > 0);
    let shown = said.text.chars().skip(from).take(REASON);
    let text: String = std::iter::repeat_n('…', cut).chain(shown).collect();
    let hits = hits.into_iter().filter(|at| (from..from + REASON).contains(at)).map(|at| at - from + cut).collect();
    Why { label, text, hits }
}

/// A query's words, lowercased.
fn words(query: &str) -> Vec<Vec<char>> {
    query.split_whitespace().map(lower).collect()
}

/// Where `word` is in `text`; `starts`: at a word's start alone (Chinese and Japanese put no space
/// between words: anywhere there).
fn places_of<'a>(text: &'a [char], word: &'a [char], starts: bool) -> impl Iterator<Item = usize> + 'a {
    let spaced = |c: char| c.is_alphanumeric() && c < '\u{2E80}';
    let start = move |at: usize| at == 0 || !spaced(text[at - 1]) || !spaced(text[at]);
    let found = text.windows(word.len()).enumerate().filter(move |(_, w)| *w == word).map(|(at, _)| at);
    found.filter(move |at| !starts || start(*at))
}

/// The chars of `text` that `word` is in.
fn chars_of<'a>(text: &'a [char], word: &'a [char], starts: bool) -> impl Iterator<Item = usize> + 'a {
    places_of(text, word, starts).flat_map(|at| at..at + word.len())
}

/// A file as listed: its path, the chars of it the query matched (indices, ascending), and
/// whether it was opened recently.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRow {
    pub path: String,
    pub hits: Vec<usize>,
    pub recent: bool,
}

/// A folder's files: being read, read (`cut`: there were more than were listed), or not read and why.
#[derive(Clone, Debug, PartialEq)]
pub enum Files {
    Reading,
    Read { paths: Vec<String>, cut: bool },
    Unread(&'static str),
}

/// Drilled into a place: its files are listed. `back`: the place query to return to, and its
/// highlighted row.
#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    pub row: PlaceRow,
    pub back: (String, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoTo {
    /// Tasks and workspaces, most recently used first, the checkouts, the tasks done; the current place last.
    pub places: Vec<PlaceRow>,
    pub drill: Option<Drill>,
    /// Each folder's files, read once while the palette is open.
    pub files: Vec<(String, Files)>,
    /// The drilled folder's files the query matches, best first, at most `MOST_ROWS`.
    pub rows: Vec<FileRow>,
    /// The files opened recently, newest first, as paths: ranked ahead in a folder that holds them.
    pub recent: Vec<String>,
}

impl GoTo {
    /// The places every word of `query` finds, best first, at most `MOST_PLACES`: by how (`Tier`),
    /// how well, then in their order. Nothing typed: the tasks and workspaces, the one on show
    /// left out, so the first is the one before it.
    pub fn place_matches(&self, query: &str) -> Vec<&PlaceRow> {
        let words = words(query);
        if words.is_empty() {
            let listed = self.places.iter().filter(|row| !row.current && !matches!(row.place, Place::Checkout(_)));
            return listed.take(MOST_PLACES).collect();
        }
        let found = self.places.iter().filter_map(|row| Some((row.found(&words)?, row)));
        let mut found: Vec<((Tier, i64), &PlaceRow)> = found.collect();
        found.sort_by_key(|((tier, score), _)| (*tier, -score));
        // Hundreds are done: they never crowd one not done out of the list.
        let mut room = MOST_PLACES.saturating_sub(found.iter().filter(|(_, row)| !row.past()).count());
        found.retain(|(_, row)| {
            let fits = !row.past() || room > 0;
            room = room.saturating_sub(usize::from(row.past()));
            fits
        });
        found.into_iter().take(MOST_PLACES).map(|(_, row)| row).collect()
    }

    pub fn files_of(&self, folder: &str) -> Option<&Files> {
        self.files.iter().find(|(of, _)| of == folder).map(|(_, files)| files)
    }

    /// Ranks the drilled folder's files for `query` again.
    pub fn refresh(&mut self, query: &str) {
        let folder = self.drill.as_ref().and_then(|drill| drill.row.folder.as_deref());
        self.rows = match folder.and_then(|folder| Some((folder, self.files_of(folder)?))) {
            Some((folder, Files::Read { paths, .. })) => {
                let inside = format!("{}/", folder.trim_end_matches('/'));
                let recent: Vec<&str> = self.recent.iter().filter_map(|path| path.strip_prefix(&inside)).collect();
                file_matches(paths, query, &recent)
            }
            _ => Vec::new(),
        };
    }
}

/// The paths `query` runs through, best first: a match in the file's name before one in its
/// folders, a name it starts before one it runs through, then by the scorer (word starts and
/// runs), then a recent file, then shorter, then in their order; at most `MOST_ROWS`. Nothing
/// typed: the recent files, then the shortest. Each with the letters it matched.
pub fn file_matches(paths: &[String], query: &str, recent: &[&str]) -> Vec<FileRow> {
    let query = letters(query);
    let ranked = |at: usize, path: &String| {
        let (kind, score) = file_score(&query, path)?;
        let seen = recent.iter().position(|seen| *seen == path.as_str()).unwrap_or(usize::MAX);
        Some((std::cmp::Reverse(kind), -score, seen, path.len(), at))
    };
    let mut found: Vec<_> = paths.iter().enumerate().filter_map(|(at, path)| ranked(at, path)).collect();
    let most = MOST_ROWS.min(found.len());
    // Only the best are listed: no need to sort the rest of 50,000.
    if most > 0 && most < found.len() {
        found.select_nth_unstable(most - 1);
        found.truncate(most);
    }
    found.sort_unstable();
    let row = |kind, seen, path: &String| FileRow {
        path: path.clone(),
        hits: file_hits(&query, path, kind),
        recent: seen != usize::MAX,
    };
    found.into_iter().map(|(std::cmp::Reverse(kind), _, seen, _, at)| row(kind, seen, &paths[at])).collect()
}

/// The heading over file row `at`, with nothing typed (VS Code's "recently opened"): `recent`
/// over the first recent file, `files` over the first other after them. Typed: none.
pub fn file_heading(rows: &[FileRow], at: usize, query: &str) -> Option<&'static str> {
    let recent = |at: usize| rows.get(at).is_some_and(|row| row.recent);
    match (letters(query).is_empty(), at.checked_sub(1)) {
        (false, _) => None,
        (true, None) => recent(0).then_some("recent"),
        (true, Some(before)) => (recent(before) && !recent(at) && at < rows.len()).then_some("files"),
    }
}

/// The chars of `path` that `query` matched, as `file_score` found it (`kind`): in the name, or
/// through the path; a long query's letters where it is whole.
fn file_hits(query: &[char], path: &str, kind: u8) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let (text, offset) = match kind {
        0 => (path, 0),
        _ => (name, path.chars().count() - name.chars().count()),
    };
    let taken = if query.len() > MOST_SCORED {
        let (chars, from) = lowered(text);
        let at = chars.windows(query.len()).position(|w| w == query);
        let mut taken: Vec<usize> = at.map(|at| from[at..at + query.len()].to_vec()).unwrap_or_default();
        taken.dedup();
        taken
    } else {
        hits(query, text).map(|(_, taken)| taken).unwrap_or_default()
    };
    taken.into_iter().map(|at| at + offset).collect()
}

/// How well `query` matches a file at `path`: its kind of match (2: its name starts with it, 1:
/// it is in its name, 0: only in the path), and the scorer's score within that. `None`: it does
/// not run through the path. A long query must be in it whole.
fn file_score(query: &[char], path: &str) -> Option<(u8, i64)> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if query.len() > MOST_SCORED {
        let typed: String = query.iter().collect();
        let lower = |text: &str| text.chars().flat_map(char::to_lowercase).collect::<String>();
        let (name, path) = (lower(name), lower(path));
        return match (name.find(&typed), path.contains(&typed)) {
            (Some(0), _) => Some((2, 0)),
            (Some(_), _) => Some((1, 0)),
            (None, true) => Some((0, 0)),
            (None, false) => None,
        };
    }
    if !runs_through(query, path) {
        return None;
    }
    let named = runs_through(query, name).then(|| score(query, name)).flatten();
    let start = || {
        let mut letters = name.chars().flat_map(char::to_lowercase);
        query.iter().all(|q| letters.next() == Some(*q))
    };
    match named {
        Some(named) => Some((if start() { 2 } else { 1 }, named)),
        None => Some((0, score(query, path)?)),
    }
}

/// Whether `query`'s letters are in `text` in order, case aside: a cheap test before the scorer.
fn runs_through(query: &[char], text: &str) -> bool {
    let mut letters = text.chars().flat_map(char::to_lowercase);
    query.iter().all(|q| letters.any(|c| c == *q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, detail: &str) -> PlaceRow {
        let place = Place::Checkout(format!("/code/{name}"));
        let (name, detail) = (name.into(), detail.into());
        PlaceRow {
            place,
            name,
            detail,
            folder: None,
            current: false,
            state: None,
            at: None,
            said: Vec::new(),
            prs: Vec::new(),
        }
    }

    fn task(id: TaskId, name: &str, detail: &str, said: &[(What, &str)]) -> PlaceRow {
        let said = said.iter().map(|(what, text)| Said::new(*what, text)).collect();
        PlaceRow { place: Place::Task(id), said, ..row(name, detail) }
    }

    fn names(goto: &GoTo, query: &str) -> Vec<String> {
        goto.place_matches(query).into_iter().map(|row| row.name.clone()).collect()
    }

    #[test]
    fn a_name_match_ranks_above_a_detail_match_and_letters_apart_come_last() {
        let places = vec![row("docs", "app · main"), row("app", "~/code/app · main"), row("fix-login", "app · fix")];
        let goto = GoTo { places, ..GoTo::default() };
        // Checkouts are listed once something is typed.
        assert!(names(&goto, "").is_empty());
        // "app" names one; the others hold it in their detail, behind it.
        assert_eq!(names(&goto, "app"), ["app", "docs", "fix-login"]);
        assert_eq!(names(&goto, "fxl"), ["fix-login"]);
        // Not through a detail: a path has most letters.
        assert!(names(&goto, "cdp").is_empty());
        assert!(names(&goto, "zzz").is_empty());
    }

    /// Four tasks, the last on show.
    fn tasks() -> GoTo {
        let long = "users who sign in land on the login page again after a token refresh, find out why";
        let places = vec![
            task(
                633,
                "City beam",
                "ottospace · amber-fox",
                &[(What::State, "Running"), (What::Prompt, "draw 629 beams")],
            ),
            task(629, "Fix the loop", "flow · quiet-harbor", &[(What::State, "Needs you"), (What::Prompt, long)]),
            task(571, "Gateway timeouts", "flow · bold-heron", &[(What::Open, "https://grafana.dev/d/gw?orgId=1")]),
            PlaceRow { current: true, ..task(540, "Typing", "ottospace", &[(What::Project, "#speed")]) },
        ];
        GoTo { places, ..GoTo::default() }
    }

    #[test]
    fn a_task_is_found_by_its_id_name_place_state_project_open_page_and_prompt() {
        let goto = tasks();
        // Nothing typed: the one before the one on show first.
        assert_eq!(names(&goto, ""), ["City beam", "Fix the loop", "Gateway timeouts"]);
        // Its whole id before a prompt that has the number; not a part of one.
        assert_eq!(names(&goto, "629"), ["Fix the loop", "City beam"]);
        assert_eq!((names(&goto, "#571"), names(&goto, "57").len()), (vec!["Gateway timeouts".to_string()], 0));
        assert_eq!(names(&goto, "heron"), ["Gateway timeouts"]);
        assert_eq!(names(&goto, "needs"), ["Fix the loop"]);
        assert_eq!(names(&goto, "#speed"), ["Typing"]);
        assert_eq!(names(&goto, "grafana.dev/d"), ["Gateway timeouts"]);
        assert_eq!(names(&goto, "Token Refresh"), ["Fix the loop"]);
        // Words of a prompt from their start: not `ken`.
        assert!(names(&goto, "ken").is_empty());
        // Every word, each anywhere.
        assert_eq!(names(&goto, "flow login"), ["Fix the loop"]);
        assert!(names(&goto, "ottospace login").is_empty());
        // Inside a word of what a pane shows: a file's name runs its words together.
        assert_eq!(names(&goto, "fana.dev"), ["Gateway timeouts"]);
        let places = vec![task(1, "Loop", "", &[(What::Prompt, "ログイン後に戻る fix")])];
        assert_eq!(names(&GoTo { places, ..GoTo::default() }, "後に"), ["Loop"]);
    }

    #[test]
    fn a_task_is_found_by_its_pull_requests_its_own_before_one_it_only_names() {
        let link = |number, own| Link { repo: Some("o/app".into()), number, own };
        let own = |number, words: &str| (link(number, true), Said::new(What::Pr, words));
        let named = |number| (link(number, false), Said::new(What::NamedPr, &format!("#{number} Other words")));
        let with = |row, prs| PlaceRow { prs, ..row };
        let places = vec![
            task(1, "Filed about it", "", &[(What::Prompt, "see 7645")]),
            with(task(2, "Reviews", "", &[]), vec![named(7645)]),
            with(
                task(3, "Redact", "", &[(What::State, "Running")]),
                vec![own(7645, "#7645 Hide secrets · draft"), own(7646, "#7646 Then names · failing")],
            ),
        ];
        let goto = GoTo { places, ..GoTo::default() };
        let all = ["Redact", "Reviews", "Filed about it"];
        assert_eq!(names(&goto, "7645"), all);
        for typed in ["#7645", "app#7645", "o/app#7645", "https://github.com/o/app/pull/7645/files"] {
            assert_eq!(names(&goto, typed), all[..2], "{typed}");
        }
        // Another repository's, or a part of a number.
        for typed in ["o/other#7645", "other#7645"] {
            assert!(names(&goto, typed).is_empty(), "{typed}");
        }
        assert_eq!(names(&goto, "764"), ["Filed about it"], "its prompt's: no pull request's");
        // Any of a stack; its title and how it stands; with the task's state.
        assert_eq!(names(&goto, "7646"), ["Redact"]);
        for typed in ["secrets", "failing", "7645 running", "draft run"] {
            assert_eq!(names(&goto, typed), ["Redact"], "{typed}");
        }
        // One only named is found by its number, not its words.
        assert!(names(&goto, "other").is_empty());
        let row = &goto.places[2];
        assert_eq!((row.pr(), goto.places[1].pr()), (Some((7646, 1)), None));
        // The number the row says is lit there; its title is still said.
        let shown = row.lit("7646");
        assert_eq!((shown.pr, shown.why.is_some(), row.lit("7645").pr), (true, true, false));
        let bare = PlaceRow { prs: vec![own(7646, "#7646")], ..row.clone() };
        assert_eq!((bare.lit("7646").pr, bare.lit("7646").why), (true, None));
        let why = row.lit("7645").why.unwrap();
        assert_eq!((why.label, why.text.as_str(), why.hits), ("PR", "#7645 Hide secrets · draft", vec![1, 2, 3, 4]));
    }

    #[test]
    fn tasks_done_never_crowd_one_not_done_out() {
        let done = |id| PlaceRow { state: Some(Group::Done), ..task(id, &format!("app {id}"), "", &[]) };
        let mut places: Vec<PlaceRow> = (1..=MOST_PLACES as TaskId + 9).map(done).collect();
        places.extend([task(100, "the app", "", &[]), task(101, "loop", "app", &[])]);
        let goto = GoTo { places, ..GoTo::default() };
        let rows = names(&goto, "app");
        assert_eq!(
            (rows.len(), rows[MOST_PLACES - 2..].to_vec()),
            (MOST_PLACES, vec!["the app".into(), "loop".into()])
        );
        assert_eq!(names(&goto, "12"), ["app 12"]);
    }

    #[test]
    fn a_reason_shows_the_word_the_row_does_not() {
        // `app` is in the row, and in the prompt far before `token`.
        let prompt = format!("the app {} token end", "x ".repeat(REASON));
        let why = task(1, "Loop", "app", &[(What::Prompt, &prompt)]).lit("app token").why.expect("quoted");
        assert!(why.text.contains("token"), "{}", why.text);
    }

    #[test]
    fn a_row_lights_what_it_shows_and_quotes_what_it_does_not() {
        let goto = tasks();
        let lit = |at: usize, query: &str| goto.places[at].lit(query);
        assert_eq!(lit(0, "beam"), Lit { name: (5..9).collect(), ..Lit::default() });
        assert_eq!(lit(0, "fox").detail, [18, 19, 20]);
        // Its mark says its state.
        assert_eq!(lit(0, "running"), Lit::default());
        let why = lit(1, "flow token").why.expect("quoted");
        assert_eq!(why.label, "prompt");
        assert!(why.text.starts_with("…on the login page again after a token"), "{}", why.text);
        let quoted: String = why.hits.iter().filter_map(|at| why.text.chars().nth(*at)).collect();
        assert_eq!(quoted, "token");
        assert_eq!(lit(2, "grafana").why.map(|why| (why.label, why.hits)), Some(("open", (8..15).collect())));
    }

    fn strings(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| path.to_string()).collect()
    }

    /// `file_matches`' paths, in order.
    fn listed(paths: &[String], query: &str, recent: &[&str]) -> Vec<String> {
        file_matches(paths, query, recent).into_iter().map(|row| row.path).collect()
    }

    #[test]
    fn files_rank_by_score_then_length_and_stop_at_most_rows() {
        let paths = strings(&["src/main.rs", "README.md", "src/model/main_window.rs", "docs/m.md"]);
        assert_eq!(listed(&paths, "main", &[]), ["src/main.rs", "src/model/main_window.rs"]);
        // Nothing typed: the shortest first, top-level files before deep ones.
        assert_eq!(listed(&paths, "", &[])[..2], ["README.md", "docs/m.md"]);
        let many: Vec<String> = (0..MOST_ROWS * 2).map(|n| format!("f{n}.rs")).collect();
        assert_eq!(listed(&many, "f", &[]).len(), MOST_ROWS);
        // The best of many, in order: the same as a full sort.
        assert_eq!(listed(&many, "f1", &[])[..3], ["f1.rs", "f10.rs", "f11.rs"]);
    }

    #[test]
    fn a_match_in_the_name_beats_one_in_the_folders_and_a_name_start_beats_both() {
        let paths = strings(&["model/tests/a.rs", "src/model.rs", "src/remodel.rs", "app/mod_el.rs"]);
        // "model" in the folders alone comes last; the name that starts with it first.
        let found = listed(&paths, "model", &[]);
        assert_eq!((found[0].as_str(), found[3].as_str()), ("src/model.rs", "model/tests/a.rs"));
        // A path query: through the folders and the name.
        assert_eq!(listed(&paths, "tests/a", &[]), ["model/tests/a.rs"]);
        assert_eq!(listed(&paths, "MODEL", &[])[0], "src/model.rs");
        assert!(listed(&paths, "zzz", &[]).is_empty());
    }

    #[test]
    fn a_long_query_is_found_whole() {
        let long = "x".repeat(MOST_SCORED + 1);
        let paths = strings(&[&format!("a/{long}.rs"), &format!("{long}/b.rs"), "c/x.rs"]);
        assert_eq!(listed(&paths, &long, &[]), [format!("a/{long}.rs"), format!("{long}/b.rs")]);
    }

    #[test]
    fn a_recent_file_comes_first_among_its_kind_and_first_with_nothing_typed() {
        let paths = strings(&["src/a.rs", "src/app.rs", "docs/deep/apple.md"]);
        assert_eq!(listed(&paths, "", &["docs/deep/apple.md"])[0], "docs/deep/apple.md");
        assert_eq!(listed(&paths, "ap", &["docs/deep/apple.md"]), ["docs/deep/apple.md", "src/app.rs"]);
        // A better match by the scorer stays ahead of a recent one (review).
        let two = strings(&["src/ml.rs", "src/mxl.rs"]);
        assert_eq!(listed(&two, "ml", &["src/mxl.rs"]), ["src/ml.rs", "src/mxl.rs"]);
        // A recent file whose match is only in its folders stays behind a match in a name.
        assert_eq!(listed(&paths, "src", &["src/a.rs"])[..2], ["src/a.rs", "src/app.rs"]);
    }

    /// Each row's lit letters, as the path with them in capitals.
    fn lit(paths: &[String], query: &str, recent: &[&str]) -> Vec<String> {
        let up = |row: FileRow| {
            let chars = row.path.chars().enumerate();
            chars.map(|(i, c)| if row.hits.contains(&i) { c.to_ascii_uppercase() } else { c }).collect()
        };
        file_matches(paths, query, recent).into_iter().map(up).collect()
    }

    #[test]
    fn a_row_lights_the_letters_it_matched_in_its_name_or_through_its_path() {
        let paths = strings(&["src/model/main.rs", "model/tests/a.rs", "émoji/ab.md"]);
        // In the name: only there, though the folders hold the letters too.
        assert_eq!(lit(&paths, "ma", &[])[0], "src/model/MAin.rs");
        // Only through the path: across folders and name.
        assert_eq!(lit(&paths, "mta", &[]), ["Model/Tests/A.rs"]);
        // Chars, not bytes: after `é` the name's letters are where they are.
        assert_eq!(lit(&paths, "ab", &[]), ["émoji/AB.md"]);
        // Nothing typed lights nothing.
        assert!(file_matches(&paths, "", &[]).iter().all(|row| row.hits.is_empty()));
        // A long query: its letters where it is whole.
        let long = "x".repeat(MOST_SCORED + 1);
        let paths = strings(&[&format!("é/{long}.rs")]);
        assert_eq!(file_matches(&paths, &long, &[])[0].hits, (2..2 + long.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_row_says_whether_it_is_recent() {
        let paths = strings(&["src/a.rs", "src/app.rs"]);
        let recent: Vec<bool> = file_matches(&paths, "", &["src/app.rs"]).iter().map(|row| row.recent).collect();
        assert_eq!(recent, [true, false]);
    }

    #[test]
    fn nothing_typed_heads_the_recent_files_and_the_rest() {
        let paths = strings(&["src/a.rs", "src/app.rs", "b.rs"]);
        let heads = |query: &str, recent: &[&str]| {
            let rows = file_matches(&paths, query, recent);
            (0..=rows.len()).map(|at| file_heading(&rows, at, query)).collect::<Vec<_>>()
        };
        assert_eq!(heads("", &["src/app.rs"]), [Some("recent"), Some("files"), None, None]);
        // All recent: no `files`. None recent, or typed: no heading.
        assert_eq!(heads("", &["src/a.rs", "src/app.rs", "b.rs"]), [Some("recent"), None, None, None]);
        assert_eq!(heads("", &[]), [None; 4]);
        assert!(heads("a", &["src/app.rs"]).iter().all(Option::is_none));
        assert_eq!(heads(" ", &["src/app.rs"])[0], Some("recent"));
    }

    /// Typed one letter at a time over 50,000 paths: each keystroke's ranking, in milliseconds.
    /// `cargo test -p ottospace-core --release -- --ignored fifty_thousand --nocapture`
    #[test]
    #[ignore = "a measure, not a check"]
    fn fifty_thousand_files_rank_as_you_type() {
        let words = ["src", "model", "views", "tests", "components", "util", "api", "lib", "core", "shell"];
        let paths: Vec<String> = (0..50_000)
            .map(|n| format!("{}/{}/{}_{n}.rs", words[n % 10], words[(n / 10) % 10], words[(n / 100) % 10]))
            .collect();
        for query in ["m", "mo", "mod", "mode", "model", "model/v", "model/vie", "model/views_12"] {
            let start = std::time::Instant::now();
            let rows = file_matches(&paths, query, &[]);
            println!("{query:>16}: {:>6.1} ms, {} rows", start.elapsed().as_secs_f64() * 1000., rows.len());
        }
        // Every name the same long start, the start pasted whole (review): matched in one piece.
        let long = "a".repeat(180);
        let paths: Vec<String> = (0..50_000).map(|n| format!("src/{long}{n}.rs")).collect();
        let start = std::time::Instant::now();
        let rows = file_matches(&paths, &long, &[]);
        println!("{:>16}: {:>6.1} ms, {} rows", "180 letters", start.elapsed().as_secs_f64() * 1000., rows.len());
    }
}
