//! Code that only moved in a change, within a file or to another: found over the whole change's
//! patches, then said on one file's rows. Lines are the same but for indentation; one edited in the
//! move joins its block. Pure: the shell runs git and draws. Design: `docs/ai/editor/plan.md`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::diff::Sign;
use crate::review::{Patch, Row, generated};

/// A block is at least this many lines that say something (no brace, no import)...
const MIN_LINES: usize = 3;
/// ...and this many letters and digits.
const MIN_LETTERS: usize = 60;
/// A line there more often than this starts no block: `return None;`.
const MAX_SAME: usize = 8;
/// The most text compared, in bytes, a line at least 32: past it (made-up, much repeated code) no moves.
const MAX_WORK: usize = 32 << 20;

/// Where a half of a move is: its file, by place in the change, and its lines there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Half {
    pub file: usize,
    pub lines: [u32; 2],
    /// Its first line that is not blank.
    pub head: u32,
}

/// Lines that went from `away` (of the files as they were) to `here` (as they are).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub away: Half,
    pub here: Half,
    /// Each line edited on the way: its number now, and what it said before.
    pub edits: Vec<(u32, String)>,
}

/// A half of a move on the rows of its file's diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Its first and last row.
    pub rows: [u32; 2],
    /// It left from here; else it came here.
    pub away: bool,
    /// Its first row that is not blank: where its label is.
    pub at: u32,
    /// Its lines that are not blank, and how many of them were edited.
    pub lines: u32,
    pub edited: u32,
    /// The number of line `at`, and of the other half's: each names the other.
    pub line: u32,
    pub to: u32,
    /// The other half's file, absolute; none: this one.
    pub file: Option<String>,
    /// What that file was renamed from, in the change (`Patch::from`).
    pub from: Option<String>,
    /// The function or type it is, if one starts in it.
    pub name: Option<String>,
}

impl Moved {
    /// Its lines that only moved: where it came to, an edited one is a change.
    pub fn only_moved(&self) -> u32 {
        self.lines - if self.away { 0 } else { self.edited }
    }
}

/// How many of a diff's lines only moved: a move within it is both its halves, counted once.
pub fn count(moved: &[Moved]) -> u32 {
    moved.iter().filter(|half| !half.away || half.file.is_some()).map(Moved::only_moved).sum()
}

/// A line removed or added in the change.
struct Line<'a> {
    file: usize,
    /// Which of its file's stretches of changes it is in.
    hunk: usize,
    at: u32,
    text: &'a str,
}

impl Line<'_> {
    fn letters(&self) -> usize {
        self.text.chars().filter(|c| c.is_alphanumeric()).count()
    }

    /// It says something: no brace, blank or import.
    fn says(&self) -> bool {
        const IMPORTS: &[&str] = &["use ", "pub use ", "import ", "from ", "} from ", "export * from ", "#include"];
        self.letters() >= 4 && !IMPORTS.iter().any(|start| self.text.trim().starts_with(start))
    }

    /// The same line, its indentation aside; in one stretch of changes with it, or code only
    /// indented anew would read as moved.
    fn same(&self, other: &Line) -> bool {
        let beside = (self.file, self.hunk) == (other.file, other.hunk);
        self.text.trim() == other.text.trim() && (!beside || self.text == other.text)
    }

    /// Edited, but still that line: most of it is the same at its start and its end.
    fn like(&self, other: &Line) -> bool {
        let (a, b) = (self.text.trim(), other.text.trim());
        let [was, now] = words(a, b);
        let kept = a.len() - was.len() + b.len() - now.len();
        self.letters().min(other.letters()) >= 8 && kept * 10 >= (a.len() + b.len()) * 7
    }
}

/// What differs between two lines: what is left of each between their shared start and end.
pub fn words(was: &str, now: &str) -> [Range<usize>; 2] {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize = was.chars().zip(now.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let ends = was[start..].chars().rev().zip(now[start..].chars().rev());
    let end: usize = ends.take_while(same).map(|(c, _)| c.len_utf8()).sum();
    [start..was.len() - end, start..now.len() - end]
}

/// The moves of a change: `files`, each with its path and its patch, unchanged lines or none.
/// Files a tool writes have none.
pub fn find(files: &[(String, Patch)]) -> Vec<Move> {
    let (mut gone, mut come) = (Vec::new(), Vec::new());
    for (file, (_, patch)) in files.iter().enumerate().filter(|(_, (path, _))| !generated(path)) {
        let mut hunk = 0;
        for row in &patch.rows {
            match row {
                Row::Hunk { .. } | Row::Line { sign: Sign::Context, .. } => hunk += 1,
                Row::Line { sign: Sign::Removed, old: Some(at), text, .. } => {
                    gone.push(Line { file, hunk, at: *at, text })
                }
                Row::Line { sign: Sign::Added, new: Some(at), text, .. } => {
                    come.push(Line { file, hunk, at: *at, text })
                }
                Row::Line { .. } => {}
            }
        }
    }
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, line) in come.iter().enumerate() {
        places.entry(line.text.trim()).or_default().push(at);
    }
    let mut often: HashMap<&str, usize> = HashMap::new();
    gone.iter().for_each(|line| *often.entry(line.text.trim()).or_default() += 1);
    let mut work = MAX_WORK;
    // Every run of lines that are the same on both sides, grown from each line that says something.
    let mut seen = HashSet::new();
    let mut runs: Vec<Vec<Pair>> = Vec::new();
    for (from, line) in gone.iter().enumerate().filter(|(_, line)| line.says()) {
        if often[line.text.trim()] > MAX_SAME {
            continue;
        }
        let there = places.get(line.text.trim()).filter(|there| there.len() <= MAX_SAME);
        for &to in there.into_iter().flatten().filter(|to| line.same(&come[**to])) {
            if seen.contains(&(from, to)) {
                continue;
            }
            let mut run = grow(&gone, &come, (from, to), false, &mut work);
            run.reverse();
            run.push((from, to, true));
            run.extend(grow(&gone, &come, (from, to), true, &mut work));
            if work == 0 {
                return Vec::new();
            }
            seen.extend(run.iter().map(|(from, to, _)| (*from, *to)));
            runs.push(run);
        }
    }
    let letters = |run: &[Pair]| run.iter().filter(|(.., same)| *same).map(|(from, ..)| gone[*from].letters()).sum();
    // The most said first: a line is in one move.
    runs.sort_by_key(|run| std::cmp::Reverse(letters(run)));
    let (mut left, mut landed) = (HashSet::new(), HashSet::new());
    let mut moves = Vec::new();
    for run in runs {
        let free = |(from, to, _): &Pair| !left.contains(from) && !landed.contains(to);
        let pieces: Vec<Vec<Pair>> =
            run.chunk_by(|a, b| free(a) == free(b)).filter(|piece| free(&piece[0])).map(<[Pair]>::to_vec).collect();
        for piece in pieces {
            let says = piece.iter().filter(|(from, _, same)| *same && gone[*from].says()).count();
            let said: usize = letters(&piece);
            if says < MIN_LINES || said < MIN_LETTERS {
                continue;
            }
            left.extend(piece.iter().map(|(from, ..)| *from));
            landed.extend(piece.iter().map(|(_, to, _)| *to));
            let (first, last) = (piece[0], piece[piece.len() - 1]);
            let edits = piece.iter().filter(|(.., same)| !same);
            moves.push(Move {
                away: half(&gone, [first.0, last.0], &mut left),
                here: half(&come, [first.1, last.1], &mut landed),
                edits: edits.map(|(from, to, _)| (come[*to].at, gone[*from].text.to_string())).collect(),
            });
        }
    }
    moves
}

/// A line removed and the line added it became, by place; the same, or edited.
type Pair = (usize, usize, bool);

/// The line after `at` in its stretch of `lines`, or before it.
fn beside(lines: &[Line], at: usize, down: bool) -> Option<usize> {
    let next = if down { at + 1 } else { at.checked_sub(1)? };
    let (line, other) = (&lines[at], lines.get(next)?);
    ((line.file, line.hunk) == (other.file, other.hunk) && line.at.abs_diff(other.at) == 1).then_some(next)
}

/// The pairs that go on from one, down or up: the same lines, and single edited ones among them. Each
/// takes from `work`; none left, it stops.
fn grow(gone: &[Line], come: &[Line], (mut from, mut to): (usize, usize), down: bool, work: &mut usize) -> Vec<Pair> {
    let mut run: Vec<Pair> = Vec::new();
    while let Some(next) = beside(gone, from, down).zip(beside(come, to, down)) {
        (from, to) = next;
        *work = work.saturating_sub(gone[from].text.len().max(32));
        if *work == 0 {
            break;
        }
        let same = gone[from].same(&come[to]);
        if !same && (run.last().is_some_and(|(.., same)| !same) || !gone[from].like(&come[to])) {
            break;
        }
        run.push((from, to, same));
    }
    run
}

/// Lines `first` to `last` of `lines`, with a blank one at either end no move has: it went along.
fn half(lines: &[Line], [first, last]: [usize; 2], taken: &mut HashSet<usize>) -> Half {
    let mut blank = |at: usize, down| {
        let next = beside(lines, at, down).filter(|next| lines[*next].text.trim().is_empty() && !taken.contains(next));
        taken.extend(next);
        next.unwrap_or(at)
    };
    let (first, last) = (blank(first, false), blank(last, true));
    let head =
        lines[first..=last].iter().find(|line| !line.text.trim().is_empty()).map_or(lines[first].at, |line| line.at);
    Half { file: lines[first].file, lines: [lines[first].at, lines[last].at], head }
}

/// `patch`, the diff of file `file` of the change `files`, with its halves of `moves` on its rows. A
/// line edited in one has the line it was over it, a removed one with no number. `root` starts the
/// other files' paths.
pub fn mark(mut patch: Patch, file: usize, files: &[(String, Patch)], moves: &[Move], root: &str) -> Patch {
    let halves = |of: &Move| [(true, of.away.clone(), of.here.clone()), (false, of.here.clone(), of.away.clone())];
    // What the change says each line is: a filter only one of the two reads runs may number them otherwise.
    let mut said: HashMap<(bool, u32), &str> = HashMap::new();
    for row in &files[file].1.rows {
        match row {
            Row::Line { sign: Sign::Removed, old: Some(at), text, .. } => said.insert((true, *at), text.trim()),
            Row::Line { sign: Sign::Added, new: Some(at), text, .. } => said.insert((false, *at), text.trim()),
            _ => None,
        };
    }
    let place = |rows: &[Row], away: bool, [first, last]: [u32; 2]| {
        let line = |row: &Row| match row {
            Row::Line { sign: Sign::Removed, old, .. } if away => *old,
            Row::Line { sign: Sign::Added, new, .. } if !away => *new,
            _ => None,
        };
        // White space hidden, or the diff cut: a line of it may not be there.
        let at = |n| rows.iter().position(|row| line(row) == Some(n));
        let (from, to) = (at(first)?, at(last)?);
        let as_said = |row: &&Row| match row {
            Row::Line { text, .. } => line(row).is_some_and(|n| said.get(&(away, n)) == Some(&text.trim())),
            Row::Hunk { .. } => false,
        };
        let there = rows[from..=to].iter().filter(as_said).count() as u32;
        (there == last + 1 - first).then_some([from, to])
    };
    // A move within the file is said on both its halves or neither: `go` goes between them.
    let both = |away: bool, half: &Half, other: &Half| {
        let there = |away, half: &Half| place(&patch.rows, away, half.lines).is_some();
        there(away, half) && (other.file != file || there(!away, other))
    };
    let ours: Vec<_> = (moves.iter().flat_map(|of| halves(of).map(|half| (of, half))))
        .filter(|(_, (away, half, other))| half.file == file && both(*away, half, other))
        .collect();
    let mut was: HashMap<u32, &str> = HashMap::new();
    for (of, _) in ours.iter().filter(|(_, (away, ..))| !away) {
        was.extend(of.edits.iter().map(|(line, text)| (*line, text.as_str())));
    }
    let rows = std::mem::take(&mut patch.rows).into_iter().flat_map(|row| {
        let over = match &row {
            Row::Line { sign: Sign::Added, new: Some(line), .. } => was.get(line),
            _ => None,
        };
        let over = over.map(|text| Row::Line { sign: Sign::Removed, old: None, new: None, text: text.to_string() });
        over.into_iter().chain([row])
    });
    patch.rows = rows.collect();
    let blank = |row: &Row| matches!(row, Row::Line { text, .. } if text.trim().is_empty());
    let mut moved: Vec<Moved> = (ours.iter())
        .filter_map(|(of, (away, half, other))| {
            let [from, to] = place(&patch.rows, *away, half.lines)?;
            // Its first line edited: the one it was is its own too.
            let edited = |line: u32| of.edits.iter().any(|(at, _)| *at == line);
            let from = from - usize::from(!away && edited(half.lines[0]));
            Some(Moved {
                rows: [from as u32, to as u32],
                away: *away,
                at: from as u32 + half.head - half.lines[0],
                lines: (patch.rows[from..=to].iter().filter(|row| !blank(row) && !stood(row))).count() as u32,
                edited: of.edits.len() as u32,
                line: half.head,
                to: other.head,
                file: (other.file != file).then(|| format!("{root}/{}", files[other.file].0)),
                from: files[other.file].1.from.clone().filter(|_| other.file != file),
                name: None,
            })
        })
        .collect();
    moved.sort_by_key(|half| half.rows);
    patch.moved = moved;
    patch
}

/// True for what an edited line was, over it (`mark`): a line of neither side of its file.
pub fn stood(row: &Row) -> bool {
    matches!(row, Row::Line { old: None, new: None, .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{parse, parse_all};

    /// `parcelIds` leaves one file for another and is exported there; its blank line is after it in
    /// one, and an import goes along with neither. Made-up code.
    const CHANGE: &str = "diff --git a/src/route/index.ts b/src/route/index.ts
--- a/src/route/index.ts
+++ b/src/route/index.ts
@@ -1,0 +2,2 @@
+import { PARCEL_STOP } from '@relay/schema';
+
@@ -9,0 +12,9 @@
+/** Ids of the route's parcel stops. */
+export function parcelIds(route?: string): Set<string> {
+  try {
+    const stops: unknown = route ? JSON.parse(route).stops : undefined;
+    return new Set(stops.filter((stop) => stop?.type === PARCEL_STOP));
+  } catch {
+    return new Set();
+  }
+}
diff --git a/src/prepare.ts b/src/prepare.ts
--- a/src/prepare.ts
+++ b/src/prepare.ts
@@ -2 +1,0 @@
-  PARCEL_STOP,
@@ -20,10 +18,0 @@ async function provision(
-/** Ids of the route's parcel stops. */
-function parcelIds(route?: string): Set<string> {
-  try {
-    const stops: unknown = route ? JSON.parse(route).stops : undefined;
-    return new Set(stops.filter((stop) => stop?.type === PARCEL_STOP));
-  } catch {
-    return new Set();
-  }
-}
-
";

    #[test]
    fn a_function_moved_to_another_file_is_one_move_with_its_edited_line() {
        let files = parse_all(CHANGE);
        assert_eq!(
            files.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(),
            ["src/route/index.ts", "src/prepare.ts"]
        );
        let moves = find(&files);
        let was = "function parcelIds(route?: string): Set<string> {";
        let want = Move {
            away: Half { file: 1, lines: [20, 29], head: 20 },
            here: Half { file: 0, lines: [12, 20], head: 12 },
            edits: vec![(13, was.into())],
        };
        assert_eq!(moves, [want]);
        // Where it came to: the line it was, over the edited one.
        let here = mark(files[0].1.clone(), 0, &files, &moves, "/w/app");
        let [half] = &here.moved[..] else { panic!("one half: {:?}", here.moved) };
        assert_eq!((half.rows, half.at, half.away, half.lines, half.edited), ([4, 13], 4, false, 9, 1));
        assert_eq!((half.line, half.to, half.file.as_deref()), (12, 20, Some("/w/app/src/prepare.ts")));
        assert_eq!(here.rows[5], Row::Line { sign: Sign::Removed, old: None, new: None, text: was.into() });
        assert_eq!((stood(&here.rows[5]), here.added, half.only_moved()), (true, 11, 8));
        // Where it left: nothing over anything; it names the other half as that names it.
        let away = mark(files[1].1.clone(), 1, &files, &moves, "/w/app");
        let [half] = &away.moved[..] else { panic!("one half: {:?}", away.moved) };
        assert_eq!((half.rows, half.away, half.lines, half.edited), ([3, 12], true, 9, 1));
        assert_eq!((half.line, half.to, half.file.as_deref()), (20, 12, Some("/w/app/src/route/index.ts")));
        assert_eq!((away.rows.len(), half.only_moved()), (13, 9));
    }

    /// A patch of `path` from lines at each start: `-` removed, `+` added.
    fn change(path: &str, hunks: &[(u32, u32, &str)]) -> String {
        let hunk = |(old, new, lines): &(u32, u32, &str)| {
            let count = |sign| lines.lines().filter(|line| line.starts_with(sign)).count();
            format!("@@ -{old},{} +{new},{} @@\n{lines}\n", count('-'), count('+'))
        };
        let hunks: String = hunks.iter().map(hunk).collect();
        format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{hunks}")
    }

    fn signed(sign: char, lines: &[&str]) -> String {
        lines.iter().map(|line| format!("{sign}{line}")).collect::<Vec<_>>().join("\n")
    }

    const SHORTEN: &[&str] = &[
        "fn shorten(label: &str, most: usize) -> String {",
        "    let mut words: Vec<&str> = label.split(' ').collect();",
        "    while words.join(\" \").len() > most && words.pop().is_some() {}",
        "    words.join(\" \")",
        "}",
    ];

    #[test]
    fn a_block_moved_within_its_file_and_indented_is_a_move() {
        let inner: Vec<String> = SHORTEN.iter().map(|line| format!("    {line}")).collect();
        let inner: Vec<&str> = inner.iter().map(String::as_str).collect();
        let text = change("a.rs", &[(3, 3, &signed('-', SHORTEN)), (40, 35, &signed('+', &inner))]);
        let files = parse_all(&text);
        let moves = find(&files);
        assert_eq!(moves.len(), 1);
        let patch = mark(parse(&text), 0, &files, &moves, "/w");
        let halves: Vec<_> = patch.moved.iter().map(|m| (m.rows, m.away, m.line, m.to, m.file.clone())).collect();
        assert_eq!(halves, [([1, 5], true, 3, 35, None), ([7, 11], false, 35, 3, None)]);
    }

    /// An unchanged line between them: two stretches, though git's hunk is one.
    #[test]
    fn an_unchanged_line_ends_a_stretch() {
        let inner: Vec<String> = SHORTEN.iter().map(|line| format!("    {line}")).collect();
        let inner: Vec<&str> = inner.iter().map(String::as_str).collect();
        let lines = format!("{}\n mod inner {{\n{}", signed('-', SHORTEN), signed('+', &inner));
        assert_eq!(find(&parse_all(&change("a.rs", &[(3, 3, &lines)]))).len(), 1);
    }

    /// The rows read otherwise than the change (a filter ran): other lines at those numbers did not move.
    #[test]
    fn rows_with_other_text_than_the_change_are_not_said_to_move() {
        let text = change("a.rs", &[(3, 3, &signed('-', SHORTEN))]) + &change("b.rs", &[(0, 1, &signed('+', SHORTEN))]);
        let files = parse_all(&text);
        let mut other = files[1].1.clone();
        other.rows.insert(1, Row::Line { sign: Sign::Added, old: None, new: Some(1), text: "// added".into() });
        for (at, row) in other.rows.iter_mut().enumerate().skip(1) {
            if let Row::Line { new, .. } = row {
                *new = Some(at as u32);
            }
        }
        assert_eq!(mark(other, 1, &files, &find(&files), "/w").moved, []);
    }

    #[test]
    fn code_only_indented_anew_where_it_is_did_not_move() {
        let inner: Vec<String> = SHORTEN.iter().map(|line| format!("    {line}")).collect();
        let inner: Vec<&str> = inner.iter().map(String::as_str).collect();
        let lines = format!("{}\n{}", signed('-', SHORTEN), signed('+', &inner));
        assert_eq!(find(&parse_all(&change("a.rs", &[(3, 3, &lines)]))), []);
    }

    #[test]
    fn imports_braces_short_blocks_and_files_a_tool_writes_are_no_moves() {
        let moved = |path: &str, lines: &[&str]| {
            let text = change(path, &[(3, 3, &signed('-', lines)), (40, 35, &signed('+', lines))]);
            find(&parse_all(&text)).len()
        };
        let imports = ["use std::collections::HashMap;", "use std::path::PathBuf;", "use std::time::Duration;"];
        assert_eq!(moved("a.rs", &imports), 0);
        assert_eq!(moved("a.rs", &["    }", "    return None;", "  }", "}"]), 0);
        assert_eq!(moved("a.rs", &SHORTEN[..2]), 0);
        assert_eq!(moved("a.rs", SHORTEN), 1);
        assert_eq!((moved("Cargo.lock", SHORTEN), moved("web/assets.lock.json", SHORTEN)), (0, 0));
    }

    /// Removed once and added twice: one of the two came from there, the other is new.
    #[test]
    fn a_line_is_in_one_move() {
        let text = change("a.rs", &[(3, 3, &signed('-', SHORTEN))])
            + &change("b.rs", &[(0, 1, &signed('+', SHORTEN)), (9, 20, &signed('+', SHORTEN))]);
        let moves = find(&parse_all(&text));
        assert_eq!(
            moves.iter().map(|of| of.here.clone()).collect::<Vec<_>>(),
            [Half { file: 1, lines: [1, 5], head: 1 }]
        );
    }

    /// A diff that leaves out a line of it (white space hidden) draws no half.
    #[test]
    fn a_half_not_whole_on_the_rows_is_not_said() {
        let text = change("a.rs", &[(3, 3, &signed('-', SHORTEN)), (40, 35, &signed('+', SHORTEN))]);
        let files = parse_all(&text);
        let mut few = parse(&text);
        assert_eq!(count(&mark(few.clone(), 0, &files, &find(&files), "/w").moved), 5, "a move, not its two halves");
        few.rows.remove(8);
        // Nor its other half in the same file: `go` would go nowhere.
        assert_eq!(mark(few, 0, &files, &find(&files), "/w").moved, []);
    }

    /// Lines much alike, in another order: each pairs with many, a long way. Given up, not worked through.
    #[test]
    fn much_repeated_code_is_given_up_on() {
        let lines = |step: usize| {
            let line = |n: usize| match n % 10 {
                0 => format!("let total_{} = sum(rows);", n / 10 * step % 120),
                _ => "x += 1;".into(),
            };
            (0..9_000).map(line).collect::<Vec<String>>()
        };
        let side = |sign, step| signed(sign, &lines(step).iter().map(String::as_str).collect::<Vec<_>>());
        let text = change("a.rs", &[(1, 0, &side('-', 1))]) + &change("b.rs", &[(0, 1, &side('+', 119))]);
        assert_eq!(find(&parse_all(&text)), []);
    }

    #[test]
    fn a_half_says_what_the_other_file_was_renamed_from() {
        let text = change("a.rs", &[(3, 3, &signed('-', SHORTEN))])
            + &change("b.rs", &[(0, 1, &signed('+', SHORTEN))])
                .replace("--- a/b.rs", "rename from old.rs\nrename to b.rs\n--- a/old.rs");
        let files = parse_all(&text);
        let from = |n: usize| mark(files[n].1.clone(), n, &files, &find(&files), "/w").moved[0].from.clone();
        assert_eq!((from(0).as_deref(), from(1)), (Some("old.rs"), None));
    }

    #[test]
    fn the_words_changed_are_between_the_shared_start_and_end() {
        assert_eq!(words("fn tick(&self) {", "pub fn tick(&self) {"), [0..0, 0..4]);
        assert_eq!(words("wait(tries)", "wait(tries, most)"), [10..10, 10..16]);
        assert_eq!(words("é = 1", "è = 1"), [0..2, 0..2]);
        assert_eq!(words("same", "same"), [4..4, 4..4]);
    }
}
