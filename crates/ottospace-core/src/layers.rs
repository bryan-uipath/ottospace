//! Which pull request of a stack each changed line of the whole stack's diff comes from. A layer is one pull
//! request's own diff of the file; a line is carried through them until one adds it, or removes it. Pure: the shell
//! runs git. Design: `docs/ai/review/stacks.md`.

use crate::diff::Sign;
use crate::pr_threads::{Lines, Side};
use crate::review::{Patch, Row};

/// One step from the stack's base to its top: a pull request's change of the file; `number` none: a change that is
/// no pull request's (its parent's branch moved on without it, or commits not pushed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub number: Option<u32>,
    pub patch: Patch,
    /// The file there, from the repository's top.
    pub path: String,
    /// Its pull request's own commit, if it ends there: its lines are those GitHub has.
    pub head: Option<String>,
}

/// Where picked rows are in one pull request's own diff, as GitHub takes a comment.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub number: u32,
    pub path: String,
    pub lines: Lines,
    /// The text of its last line.
    pub text: String,
}

/// The unchanged lines git, so GitHub, shows either side of a change.
const NEAR: u32 = 3;

/// The lines a patch takes from its old side and adds to its new one, by number, in order.
struct Changed {
    number: Option<u32>,
    removed: Vec<u32>,
    added: Vec<u32>,
}

/// The numbers of the lines of `rows` that are `of`.
fn numbers(rows: &[Row], of: Sign) -> impl Iterator<Item = u32> {
    rows.iter().filter_map(move |row| match row {
        Row::Line { sign, old, new, .. } if *sign == of => old.or(*new),
        _ => None,
    })
}

impl Changed {
    fn of(layer: &Layer) -> Self {
        let side = |of: Sign| numbers(&layer.patch.rows, of).collect();
        Self { number: layer.number, removed: side(Sign::Removed), added: side(Sign::Added) }
    }

    /// Each hunk GitHub shows, as the new side's lines `[first, end)` of each change in it, of `rows` with no
    /// context (`-U0`): changes at most twice `NEAR` apart share one.
    fn hunks(&self, rows: &[Row]) -> Vec<Vec<[u32; 2]>> {
        let mut all: Vec<Vec<[u32; 2]>> = Vec::new();
        for change in rows.split(|row| matches!(row, Row::Hunk { .. })) {
            let of = |side: Sign| numbers(change, side);
            let here = match (of(Sign::Added).min(), of(Sign::Added).max(), of(Sign::Removed).max()) {
                (Some(first), Some(last), _) => [first, last + 1],
                // Lines taken away alone: before the one now in their place.
                (_, _, Some(last)) => match carried(last + 1, &self.removed, &self.added) {
                    Some(next) => [next; 2],
                    None => continue,
                },
                _ => continue,
            };
            match all.last_mut() {
                Some(hunk) if hunk.last().is_some_and(|[_, end]| here[0] <= end + 2 * NEAR) => hunk.push(here),
                _ => all.push(vec![here]),
            }
        }
        all
    }
}

/// Line `at` of the side whose changed lines are `from`, on the side whose are `to`; none: it is one of `from`.
/// e.g. line 5, with line 2 removed and lines 1 and 2 added, is line 6.
fn carried(at: u32, from: &[u32], to: &[u32]) -> Option<u32> {
    let before = from.binary_search(&at).err()? as u32;
    // The unchanged lines keep their order: the same one among those of `to`.
    let same = at - before;
    let mut skipped = (0, to.len());
    while skipped.0 < skipped.1 {
        let mid = (skipped.0 + skipped.1) / 2;
        if to[mid] - mid as u32 <= same { skipped.0 = mid + 1 } else { skipped.1 = mid }
    }
    Some(same + skipped.0 as u32)
}

/// Each of `rows`' pull request, of `layers` from the base up: the topmost that adds an added line, the one that
/// removes a removed one. None: an unchanged line, or one no pull request changed.
pub fn owners(rows: &[Row], layers: &[Layer]) -> Vec<Option<u32>> {
    let layers: Vec<Changed> = layers.iter().map(Changed::of).collect();
    let added = |mut at: u32| {
        for layer in layers.iter().rev() {
            match carried(at, &layer.added, &layer.removed) {
                Some(under) => at = under,
                None => return layer.number,
            }
        }
        None
    };
    let removed = |mut at: u32| {
        for layer in &layers {
            match carried(at, &layer.removed, &layer.added) {
                Some(over) => at = over,
                None => return layer.number,
            }
        }
        None
    };
    let owner = |row: &Row| match row {
        Row::Line { sign: Sign::Added, new: Some(at), .. } => added(*at),
        Row::Line { sign: Sign::Removed, old: Some(at), .. } => removed(*at),
        _ => None,
    };
    rows.iter().map(owner).collect()
}

/// Where rows `first` to `last` of the whole stack's diff are in each pull request that shows one of them: those that
/// changed one, the topmost first, then those with one beside a change of theirs. In each: the lines of one side in
/// one hunk, about the last it changed.
pub fn places(rows: &[Row], [first, last]: [u32; 2], layers: &[Layer]) -> Vec<Place> {
    let Some(picked) = rows.get(first as usize..=last as usize) else { return Vec::new() };
    /// A picked row in one layer; `own`: changed there.
    struct On<'a> {
        side: Side,
        line: u32,
        own: bool,
        hunk: usize,
        text: &'a str,
    }
    let changed: Vec<Changed> = layers.iter().map(Changed::of).collect();
    let hunks: Vec<_> = changed.iter().zip(layers).map(|(changed, layer)| changed.hunks(&layer.patch.rows)).collect();
    let mut on: Vec<Vec<On>> = layers.iter().map(|_| Vec::new()).collect();
    for row in picked.iter().filter(|row| !crate::moves::stood(row)) {
        let Row::Line { sign, old, new, text } = row else { continue };
        let mut put = |at: usize, side: Side, line: u32, own: bool| {
            // One taken away: by the line now in its place.
            let new = match side {
                Side::Right => Some(line),
                Side::Left => {
                    let next = (line..).find(|line| changed[at].removed.binary_search(line).is_err());
                    next.and_then(|next| carried(next, &changed[at].removed, &changed[at].added))
                }
            };
            let near = |[from, end]: &[u32; 2]| new.is_some_and(|new| new + NEAR >= *from && new < end + NEAR);
            if let Some(hunk) = hunks[at].iter().position(|hunk| hunk.iter().any(near)) {
                on[at].push(On { side, line, own, hunk, text });
            }
        };
        match (sign, old, new) {
            (Sign::Removed, Some(line), _) => {
                let mut line = *line;
                for (at, layer) in changed.iter().enumerate() {
                    let Some(over) = carried(line, &layer.removed, &layer.added) else {
                        put(at, Side::Left, line, true);
                        break;
                    };
                    put(at, Side::Right, over, false);
                    line = over;
                }
            }
            (_, _, Some(line)) => {
                let mut line = *line;
                for (at, layer) in changed.iter().enumerate().rev() {
                    let under = carried(line, &layer.added, &layer.removed);
                    put(at, Side::Right, line, under.is_none());
                    let Some(under) = under else { break };
                    line = under;
                }
            }
            _ => {}
        }
    }
    let place = |(on, layer): (Vec<On>, &Layer)| {
        let number = layer.number.filter(|_| layer.head.is_some())?;
        let about = on.iter().rfind(|on| on.own).or(on.last())?;
        // By its lines' order there: the whole diff may show them in another.
        let kept = || on.iter().filter(|on| (on.side, on.hunk) == (about.side, about.hunk));
        let (start, end) = (kept().min_by_key(|on| on.line)?, kept().max_by_key(|on| on.line)?);
        let lines = [(start.side, start.line), (end.side, end.line)];
        let place = Place { number, path: layer.path.clone(), lines, text: end.text.to_string() };
        Some((on.iter().any(|on| on.own), place))
    };
    let (own, beside): (Vec<_>, Vec<_>) = on.into_iter().zip(layers).rev().filter_map(place).partition(|(own, _)| *own);
    own.into_iter().chain(beside).map(|(_, place)| place).collect()
}

/// The rows of the whole stack's diff that `lines` of layer `at`'s own diff are. None: one is not in the whole.
pub fn rows_of(rows: &[Row], layers: &[Layer], at: usize, lines: Lines) -> Option<[u32; 2]> {
    let changed: Vec<Changed> = layers.iter().map(Changed::of).collect();
    let down = |line: u32, under: &[Changed]| {
        under.iter().rev().try_fold(line, |line, layer| carried(line, &layer.added, &layer.removed))
    };
    let row = |(side, line): (Side, u32)| {
        let up = || changed[at + 1..].iter().try_fold(line, |line, layer| carried(line, &layer.removed, &layer.added));
        let new = (side == Side::Right).then(up).flatten();
        // Taken away there or above: by its line in the base.
        let old = match (new, side) {
            (Some(_), _) => None,
            (_, Side::Right) => Some(down(line, &changed[..=at])?),
            (_, Side::Left) => Some(down(line, &changed[..at])?),
        };
        let is = |row: &Row| match row {
            Row::Line { old: was, new: now, .. } => {
                if new.is_some() {
                    *now == new
                } else {
                    *was == old
                }
            }
            Row::Hunk { .. } => false,
        };
        rows.iter().position(is).map(|row| row as u32)
    };
    let (a, b) = (row(lines[0])?, row(lines[1])?);
    Some([a.min(b), a.max(b)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::parse;

    fn layer(number: u32, patch: &str) -> Layer {
        Layer { number: Some(number), patch: parse(patch), path: format!("{number}.rs"), head: Some("a".into()) }
    }

    fn said(whole: &str, layers: &[Layer]) -> Vec<Option<u32>> {
        let rows = parse(whole).rows;
        let owners = owners(&rows, layers);
        rows.iter().zip(owners).filter(|(row, _)| row.changed()).map(|(_, owner)| owner).collect()
    }

    /// `b` edited by #1, again by #2: #2's. What #1 took away is #1's, and a line #2 left alone.
    #[test]
    fn a_line_is_the_last_pull_requests_that_changed_it() {
        // a b c d › a B x c d › top a B2 x c
        let one = layer(1, "@@ -2 +2,2 @@\n-b\n+B\n+x\n");
        let two = layer(2, "@@ -0,0 +1 @@\n+top\n@@ -2 +3 @@\n-B\n+B2\n@@ -5 +5,0 @@\n-d\n");
        let whole = "@@ -1,4 +1,5 @@\n+top\n a\n-b\n+B2\n+x\n c\n-d\n";
        assert_eq!(said(whole, &[one.clone(), two.clone()]), [Some(2), Some(1), Some(2), Some(1), Some(2)]);
        // Commits not pushed over them are no pull request's.
        let mine = Layer { patch: parse("@@ -5,0 +6 @@\n+mine\n"), ..Default::default() };
        let whole = "@@ -1,4 +1,6 @@\n+top\n a\n-b\n+B2\n+x\n c\n-d\n+mine\n";
        assert_eq!(said(whole, &[one, two, mine]).last(), Some(&None));
    }

    /// Rows `at` of `whole`: each pull request that may have the comment, its lines there, their last one's text.
    fn spots(whole: &str, at: [u32; 2], layers: &[Layer]) -> Vec<(u32, [(Side, u32); 2], String)> {
        places(&parse(whole).rows, at, layers).into_iter().map(|on| (on.number, on.lines, on.text)).collect()
    }

    /// The last pull request that changed the line first, then those that show it beside a change of theirs.
    #[test]
    fn a_comment_is_for_the_last_pull_request_that_changed_its_line() {
        use Side::{Left, Right};
        let one = layer(1, "@@ -2 +2,2 @@\n-b\n+B\n+x\n");
        let two = layer(2, "@@ -0,0 +1 @@\n+top\n@@ -2 +3 @@\n-B\n+B2\n@@ -5 +5,0 @@\n-d\n");
        let whole = "@@ -1,4 +1,5 @@\n+top\n a\n-b\n+B2\n+x\n c\n-d\n";
        let all = [one.clone(), two.clone()];
        let on = |number, side, line, text: &str| (number, [(side, line); 2], text.to_string());
        // `B2`: #2's, and in #1 it is not. `x`: #1's, though #2 shows it. `b`: gone in #1.
        assert_eq!(spots(whole, [4, 4], &all), [on(2, Right, 3, "B2")]);
        assert_eq!(spots(whole, [5, 5], &all), [on(1, Right, 3, "x"), on(2, Right, 4, "x")]);
        assert_eq!(spots(whole, [3, 3], &all), [on(1, Left, 2, "b")]);
        // `c`, no one's: the topmost with it beside a change. `d`: #2 took it, #1 has it still.
        assert_eq!(spots(whole, [6, 6], &all), [on(2, Right, 5, "c"), on(1, Right, 4, "c")]);
        assert_eq!(spots(whole, [7, 7], &all), [on(2, Left, 5, "d"), on(1, Right, 5, "d")]);
        // Several lines: in each, those it has. Never a hunk's header.
        let [two_, one_] = &spots(whole, [4, 6], &all)[..] else { panic!() };
        assert_eq!((two_.0, two_.1, two_.2.as_str()), (2, [(Right, 3), (Right, 5)], "c"));
        assert_eq!((one_.0, one_.1, one_.2.as_str()), (1, [(Right, 3), (Right, 4)], "c"));
        assert_eq!(spots(whole, [0, 0], &all), []);
        // One whose last commit the stack has not: not its lines, so not its comment.
        assert_eq!(spots(whole, [5, 5], &[Layer { head: None, ..one }, two]), [on(2, Right, 4, "x")]);
    }

    /// The whole diff shows `-B` before `+X`; #1 has `X` first.
    #[test]
    fn a_comments_lines_are_in_its_pull_requests_order() {
        // A B C › A X B C › A X C
        let layers = [layer(1, "@@ -1,0 +2 @@\n+X\n"), layer(2, "@@ -3 +2,0 @@\n-B\n")];
        let whole = "@@ -1,3 +1,3 @@\n A\n-B\n+X\n C\n";
        let on = spots(whole, [2, 3], &layers);
        assert_eq!(on[0], (2, [(Side::Left, 3); 2], "B".into()));
        assert_eq!(on[1], (1, [(Side::Right, 2), (Side::Right, 3)], "B".into()));
        // `-B` is #2's line 3, not the base's, which is `C`.
        let rows = parse(whole).rows;
        assert_eq!(rows_of(&rows, &layers, 1, [(Side::Left, 3); 2]), Some([2, 2]));
        // Added by #1, taken by #2: in the whole there is none.
        let layers = [layer(1, "@@ -1,0 +2 @@\n+X\n"), layer(2, "@@ -2 +1,0 @@\n-X\n")];
        assert_eq!(rows_of(&rows, &layers, 0, [(Side::Right, 2); 2]), None);
    }

    /// A line past three from any change is on no pull request's page; two changes near each other are one hunk.
    #[test]
    fn a_comment_stays_in_one_hunk() {
        let rows = |changed: &[u32]| {
            let row = |n: u32| if changed.contains(&n) { format!("+{n}\n") } else { format!(" {n}\n") };
            format!("@@ -1,28 +1,30 @@\n{}", (1..=30).map(row).collect::<String>())
        };
        let near = layer(1, "@@ -9,0 +10 @@\n+10\n@@ -15,0 +17 @@\n+17\n");
        let lines = |at| spots(&rows(&[10, 17]), at, std::slice::from_ref(&near)).first().map(|on| on.1.map(|on| on.1));
        assert_eq!(
            (lines([6, 6]), lines([7, 7]), lines([20, 20]), lines([21, 21])),
            (None, Some([7; 2]), Some([20; 2]), None)
        );
        assert_eq!(lines([1, 30]), Some([7, 20]), "six between: one hunk");
        let far = layer(1, "@@ -9,0 +10 @@\n+10\n@@ -16,0 +18 @@\n+18\n");
        let lines = |at| spots(&rows(&[10, 18]), at, std::slice::from_ref(&far)).first().map(|on| on.1.map(|on| on.1));
        assert_eq!((lines([1, 30]), lines([1, 14])), (Some([15, 21]), Some([7, 13])), "seven: the last changed one's");
    }

    /// A file of `n` lines through random edits: each added line's owner is the edit that wrote it, each removed
    /// line's the one that took it.
    #[test]
    fn every_owner_is_the_edit_that_wrote_or_took_the_line() {
        let mut rng = crate::fuzz::Rng::new(7);
        for _ in 0..300 {
            // Each line: who wrote it (none: the base), and its base line.
            let base: Vec<(Option<u32>, u32)> = (1..=rng.below(12) as u32).map(|n| (None, n)).collect();
            let (mut file, mut layers, mut took) = (base.clone(), Vec::new(), std::collections::BTreeMap::new());
            let mut files = vec![file.clone()];
            for number in 1..=4u32 {
                let (mut rows, mut now) = (Vec::new(), Vec::new());
                let add = |now: &mut Vec<_>, rows: &mut Vec<Row>| {
                    let id = files.len() as u32 * 100 + now.len() as u32;
                    now.push((Some(number), id));
                    let new = Some(now.len() as u32);
                    rows.push(Row::Line { sign: Sign::Added, old: None, new, text: String::new() });
                };
                for (at, line) in file.iter().enumerate() {
                    if rng.one_in(5) {
                        add(&mut now, &mut rows);
                    }
                    if rng.one_in(4) {
                        let old = Some(at as u32 + 1);
                        rows.push(Row::Line { sign: Sign::Removed, old, new: None, text: String::new() });
                        if line.0.is_none() {
                            took.insert(line.1, number);
                        }
                    } else {
                        rows.push(Row::Hunk { skipped: 0, old: 0, new: 0 });
                        now.push(*line);
                    }
                }
                if rng.one_in(3) {
                    add(&mut now, &mut rows);
                }
                file = now;
                files.push(file.clone());
                let patch = Patch { rows, ..Default::default() };
                layers.push(Layer { number: Some(number), patch, head: Some("a".into()), ..Default::default() });
            }
            let line = |sign, old, new| Row::Line { sign, old, new, text: String::new() };
            let gone = took.keys().map(|at| line(Sign::Removed, Some(*at), None));
            let new = file.iter().zip(1..).filter(|(of, _)| of.0.is_some());
            let rows: Vec<Row> = gone.chain(new.map(|(_, at)| line(Sign::Added, None, Some(at)))).collect();
            let wrote = file.iter().filter_map(|of| of.0);
            let want: Vec<Option<u32>> = took.values().copied().chain(wrote).map(Some).collect();
            assert_eq!(owners(&rows, &layers), want);
            // Each row's place in every pull request is that very line, its owner's first.
            let line_of = |row: &Row| match row {
                Row::Line { new: Some(at), .. } => file[*at as usize - 1],
                Row::Line { old: Some(at), .. } => base[*at as usize - 1],
                _ => panic!(),
            };
            for (at, owner) in want.iter().enumerate() {
                let on = places(&rows, [at as u32; 2], &layers);
                assert_eq!(on.first().map(|on| on.number), *owner);
                for on in on {
                    let (side, line) = on.lines[1];
                    let of = &files[on.number as usize - usize::from(side == Side::Left)];
                    assert_eq!(of[line as usize - 1], line_of(&rows[at]));
                    // And back to that row.
                    let layer = on.number as usize - 1;
                    assert_eq!(rows_of(&rows, &layers, layer, on.lines), Some([at as u32; 2]));
                }
                for on in places(&rows, [rng.below(at + 1) as u32, at as u32], &layers) {
                    let [(from, start), (to, end)] = on.lines;
                    assert!(from == to && start <= end, "{on:?}");
                }
            }
        }
    }
}
