//! Go to (⌘P): one list of places (workspaces, checkouts, tasks), then a file in a place's
//! folder. Ranked by the command palette's scorer (`commands::score`). The model builds the
//! places and acts on a choice (`model/goto.rs`); this is the list and its ranking.

use crate::commands::{hits, letters, lowered, score};
use crate::tasks::TaskId;
use crate::workbook::WorkbookId;

/// What a match by detail alone is behind: every match by name, however long the query.
const DETAIL: i64 = 1 << 40;

/// The files listed at most: the best this many of a query's matches.
pub const MOST_ROWS: usize = 200;
/// A query longer than this is matched as typed, in one piece, not letter by letter: the scorer's
/// cost grows with the query times the path, and a pasted path over 50,000 files would stall.
const MOST_SCORED: usize = 32;
/// Recent files kept, newest first.
pub const MOST_RECENT: usize = 50;

/// Where a row goes: as its section's own row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Workspace(WorkbookId),
    /// A listed repository's own folder or one of its worktrees, by path.
    Checkout(String),
    Task(TaskId),
}

/// A place as listed: its name, a muted detail (a folder, a repository, a task's state), and the
/// folder its files come from, if it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceRow {
    pub place: Place,
    pub name: String,
    pub detail: String,
    pub folder: Option<String>,
    /// The place on show: listed last, and a file opens there without going anywhere.
    pub current: bool,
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

/// Drilled into a place: its files are listed. `back`: the place query to return to.
#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    pub row: PlaceRow,
    pub back: String,
    /// ⌘P opened on it (the checkout on show): Esc closes, ⌫ with nothing typed lists the places.
    pub here: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoTo {
    /// In the order shown with nothing typed: most recently used first, the current place last.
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
    /// The places `query` matches, best first, each with its score: by name, then by name and
    /// detail behind every name match. Nothing typed: all, in their order. Ties keep it.
    pub fn place_matches(&self, query: &str) -> Vec<(i64, &PlaceRow)> {
        let query = letters(query);
        let scored = |row: &PlaceRow| {
            let named = score(&query, &row.name);
            named.or_else(|| score(&query, &format!("{} {}", row.name, row.detail)).map(|s| s - DETAIL))
        };
        let mut found: Vec<(i64, &PlaceRow)> = self.places.iter().filter_map(|row| Some((scored(row)?, row))).collect();
        found.sort_by_key(|(score, _)| -score);
        found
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
        PlaceRow { place, name: name.into(), detail: detail.into(), folder: None, current: false }
    }

    fn names(goto: &GoTo, query: &str) -> Vec<String> {
        goto.place_matches(query).into_iter().map(|(_, row)| row.name.clone()).collect()
    }

    #[test]
    fn a_name_match_ranks_above_a_detail_match_and_nothing_typed_keeps_the_order() {
        let places = vec![row("docs", "app · main"), row("app", "~/code/app · main"), row("fix-login", "app · fix")];
        let goto = GoTo { places, ..GoTo::default() };
        assert_eq!(names(&goto, ""), ["docs", "app", "fix-login"]);
        // "app" names one; the others hold it in their detail, behind it.
        assert_eq!(names(&goto, "app"), ["app", "docs", "fix-login"]);
        assert_eq!(names(&goto, "fxl"), ["fix-login"]);
        assert!(names(&goto, "zzz").is_empty());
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
