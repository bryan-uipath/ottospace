//! The Curtain's other displays, while one shows a city: every repository with an agent, as a terminal
//! lists them. `agents --all` is typed, its cursor goes, the rows come one by one, and the one cursor left
//! blinks at the repository whose city shows. The decisions are here; the shell draws them.

use super::{Count, face};
use crate::model::Model;
use crate::repos::Repo;

/// What is typed over the rows.
pub const COMMAND: &str = "agents --all";
/// The rows on a display: more are in pages, the page of the city's repository shown.
pub const ROWS: usize = 8;
/// The most agents a row draws a block each for.
pub const BLOCKS: usize = 12;
const TYPE_AT: u64 = 500;
const KEY_MS: u64 = 70;
/// From the last letter to the first row, and from a row to the next.
const RUN_MS: u64 = 350;
const ROW_MS: u64 = 110;
/// The cursor is on this long, then off.
pub const BLINK_MS: u64 = 530;

/// A repository with an agent, its agents counted; last, those in no listed repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its folder. None: no listed repository.
    pub dir: Option<String>,
    pub count: Count,
    /// Its city is the one that shows.
    pub here: bool,
}

impl Row {
    /// Its blocks, `BLOCKS` in all: one that needs you is never left out for one at work, nor that for
    /// one that waits.
    pub fn blocks(&self) -> Count {
        let needs_you = self.count.needs_you.min(BLOCKS);
        let working = self.count.working.min(BLOCKS - needs_you);
        Count { working, waiting: self.count.waiting.min(BLOCKS - needs_you - working), needs_you }
    }
}

/// The rows that show, of `rows`: the page the city's repository is on, and on each the one of no repository
/// (no city comes to it).
pub fn page(rows: &[Row]) -> Vec<&Row> {
    let (listed, none): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|row| row.dir.is_some());
    let most = ROWS - none.len().min(1);
    let on = listed.iter().position(|row| row.here).unwrap_or(0) / most;
    listed.chunks(most).nth(on).unwrap_or_default().iter().copied().chain(none).collect()
}

/// The board at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Letters of `COMMAND` typed: its cursor stays until the first row is in.
    pub typed: usize,
    /// Rows in.
    pub rows: usize,
    /// The city's row's cursor is lit.
    pub cursor: bool,
    /// Blinks since that row became the city's: a block's shade steps with it.
    pub beat: u64,
}

fn typed_by() -> u64 {
    TYPE_AT + COMMAND.len() as u64 * KEY_MS + RUN_MS
}

/// When every row is in.
fn all_in() -> u64 {
    typed_by() + ROWS as u64 * ROW_MS
}

/// The width it is sized by on a display of `w` by `h`: 16:9's at most, or a wider one would cut its rows.
pub fn wide(w: f32, h: f32) -> f32 {
    w.min(h * 16. / 9.)
}

/// How it looks `now`: begun `since` (`Curtain::listed`), its city's turn begun at `turn`. Under Reduce Motion (`still`) all of
/// it at once, the cursor lit.
pub fn look(since: u64, turn: u64, now: u64, still: bool) -> Look {
    if still {
        return Look { typed: COMMAND.len(), rows: ROWS, cursor: true, beat: 0 };
    }
    let t = now.saturating_sub(since);
    let typed = (t.saturating_sub(TYPE_AT) / KEY_MS).min(COMMAND.len() as u64) as usize;
    let rows = t.checked_sub(typed_by()).map_or(0, |t| (t / ROW_MS + 1).min(ROWS as u64) as usize);
    // From the turn, or once the rows are in: lit as it comes to a row.
    let beat = now.saturating_sub(turn.max(since.saturating_add(all_in()))) / BLINK_MS;
    Look { typed, rows, cursor: beat.is_multiple_of(2), beat }
}

/// Its next frame: each `face::FRAME_MS` while it comes, then each blink. None under Reduce Motion.
pub fn wake(since: u64, turn: u64, now: u64, still: bool) -> Option<u64> {
    if still {
        return None;
    }
    let from = turn.max(since.saturating_add(all_in()));
    if now < from {
        return Some(now.saturating_add(face::FRAME_MS));
    }
    Some(from.saturating_add(((now - from) / BLINK_MS + 1).saturating_mul(BLINK_MS)))
}

impl Model {
    /// Every listed repository with an agent, in Repos' order, and `city`'s (whose city shows) even as its
    /// last one stops. Then those in none, so the rows add up to the status bar's.
    pub fn curtain_board(&self, city: &str) -> Vec<Row> {
        let tally = self.curtain_tally();
        let row = |(repo, count): (&Repo, Count)| Row { dir: Some(repo.path.clone()), count, here: repo.path == city };
        let rows = self.repos.iter().zip(tally.repos).map(row);
        let rows = rows.chain([Row { dir: None, count: tally.elsewhere, here: false }]);
        rows.filter(|row| row.here || row.count != Count::default()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(working: usize, waiting: usize, needs_you: usize) -> Count {
        Count { working, waiting, needs_you }
    }

    fn row(at: usize, here: bool) -> Row {
        Row { dir: Some(format!("/code/{at}")), count: count(1, 0, 0), here }
    }

    #[test]
    fn the_command_is_typed_then_its_cursor_goes_and_the_rows_come() {
        let at = |t: u64| look(1_000, 1_000, 1_000 + t, false);
        assert_eq!((at(0).typed, at(0).rows), (0, 0));
        assert_eq!(at(TYPE_AT + 3 * KEY_MS).typed, 3);
        let run = typed_by();
        assert_eq!((at(run - 1).typed, at(run - 1).rows, at(run).rows), (COMMAND.len(), 0, 1));
        assert_eq!(at(all_in()).rows, ROWS);
        let calm = look(1_000, 1_000, 1_000, true);
        assert_eq!((calm.typed, calm.rows, calm.cursor), (COMMAND.len(), ROWS, true));
        assert_eq!([wide(1600., 1000.), wide(5120., 1440.), wide(1080., 1920.)], [1600., 2560., 1080.]);
    }

    #[test]
    fn the_citys_cursor_blinks_and_is_lit_as_it_comes_to_a_row() {
        let turn = 60_000;
        let lit = |t: u64| look(1_000, turn, turn + t, false).cursor;
        assert_eq!([lit(0), lit(BLINK_MS - 1), lit(BLINK_MS), lit(2 * BLINK_MS)], [true, true, false, true]);
        assert_eq!(wake(1_000, turn, turn, false), Some(turn + BLINK_MS), "no frame between");
        assert_eq!(wake(1_000, turn, turn + BLINK_MS, false), Some(turn + 2 * BLINK_MS));
        assert_eq!(wake(1_000, 1_000, 1_000, false), Some(1_000 + face::FRAME_MS));
        assert_eq!(wake(1_000, turn, turn, true), None);
        // The clock's end: no overflow.
        assert!(wake(u64::MAX, u64::MAX, u64::MAX, false).is_some());
    }

    #[test]
    fn the_page_is_the_citys_and_a_waiting_agent_keeps_its_block() {
        let rows: Vec<Row> = (0..ROWS + 3).map(|at| row(at, at == ROWS + 1)).collect();
        assert_eq!(page(&rows).len(), 3);
        assert_eq!(page(&rows[..ROWS]).len(), ROWS);
        assert!(page(&[]).is_empty());
        let none = Row { dir: None, ..row(0, false) };
        let full: Vec<Row> = (0..ROWS).map(|at| row(at, at == 0)).chain([none.clone()]).collect();
        assert_eq!((page(&full).len(), page(&full).last()), (ROWS, Some(&&none)), "on every page");
        let blocks = |n: Count| Row { count: n, ..row(0, true) }.blocks();
        assert_eq!(blocks(count(40, 5, 2)), count(BLOCKS - 2, 0, 2));
        assert_eq!(blocks(count(3, 40, 2)), count(3, BLOCKS - 5, 2));
        assert_eq!(blocks(count(3, 5, 40)), count(0, 0, BLOCKS));
    }
}
