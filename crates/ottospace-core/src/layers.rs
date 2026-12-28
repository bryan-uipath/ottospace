//! Which pull request of a stack each changed line of the whole stack's diff comes from. A layer is one pull
//! request's own diff of the file; a line is carried through them until one adds it, or removes it. Pure: the shell
//! runs git. Design: `docs/ai/review/stacks.md`.

use crate::diff::Sign;
use crate::review::{Patch, Row};

/// One step from the stack's base to its top: a pull request's change of the file; `number` none: a change that is
/// no pull request's (its parent's branch moved on without it, or commits not pushed).
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub number: Option<u32>,
    pub patch: Patch,
}

/// The lines a patch takes from its old side and adds to its new one, by number, in order.
struct Lines {
    number: Option<u32>,
    removed: Vec<u32>,
    added: Vec<u32>,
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
    let lines = |layer: &Layer| {
        let side = |of: Sign| {
            layer.patch.rows.iter().filter_map(move |row| match row {
                Row::Line { sign, old, new, .. } if *sign == of => old.or(*new),
                _ => None,
            })
        };
        Lines { number: layer.number, removed: side(Sign::Removed).collect(), added: side(Sign::Added).collect() }
    };
    let layers: Vec<Lines> = layers.iter().map(lines).collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::parse;

    fn layer(number: u32, patch: &str) -> Layer {
        Layer { number: Some(number), patch: parse(patch) }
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
        let mine = Layer { number: None, patch: parse("@@ -5,0 +6 @@\n+mine\n") };
        let whole = "@@ -1,4 +1,6 @@\n+top\n a\n-b\n+B2\n+x\n c\n-d\n+mine\n";
        assert_eq!(said(whole, &[one, two, mine]).last(), Some(&None));
    }

    /// A file of `n` lines through random edits: each added line's owner is the edit that wrote it, each removed
    /// line's the one that took it.
    #[test]
    fn every_owner_is_the_edit_that_wrote_or_took_the_line() {
        let mut rng = 7u64;
        let mut next = |below: u64| {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (rng >> 33) % below
        };
        for _ in 0..300 {
            // Each line: who wrote it (none: the base), and its base line.
            let base: Vec<(Option<u32>, u32)> = (1..=next(12) as u32).map(|n| (None, n)).collect();
            let (mut file, mut layers, mut took) = (base.clone(), Vec::new(), std::collections::BTreeMap::new());
            for number in 1..=4u32 {
                let (mut rows, mut now) = (Vec::new(), Vec::new());
                let add = |now: &mut Vec<_>, rows: &mut Vec<Row>| {
                    now.push((Some(number), 0));
                    let new = Some(now.len() as u32);
                    rows.push(Row::Line { sign: Sign::Added, old: None, new, text: String::new() });
                };
                for (at, line) in file.iter().enumerate() {
                    if next(5) == 0 {
                        add(&mut now, &mut rows);
                    }
                    if next(4) == 0 {
                        let old = Some(at as u32 + 1);
                        rows.push(Row::Line { sign: Sign::Removed, old, new: None, text: String::new() });
                        if line.0.is_none() {
                            took.insert(line.1, number);
                        }
                    } else {
                        now.push(*line);
                    }
                }
                if next(3) == 0 {
                    add(&mut now, &mut rows);
                }
                file = now;
                layers.push(Layer { number: Some(number), patch: Patch { rows, ..Default::default() } });
            }
            let line = |sign, old, new| Row::Line { sign, old, new, text: String::new() };
            let gone = took.keys().map(|at| line(Sign::Removed, Some(*at), None));
            let new = file.iter().zip(1..).filter(|(of, _)| of.0.is_some());
            let rows: Vec<Row> = gone.chain(new.map(|(_, at)| line(Sign::Added, None, Some(at)))).collect();
            let wrote = file.iter().filter_map(|of| of.0);
            let want: Vec<Option<u32>> = took.values().copied().chain(wrote).map(Some).collect();
            assert_eq!(owners(&rows, &layers), want);
        }
    }
}
