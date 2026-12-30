//! The Curtain's other displays, while one shows a city: every repository with an agent, as a terminal
//! lists them. `agents --all` is typed, its cursor goes, the rows come one by one, and the one cursor left
//! blinks at the repository whose city shows. With the `workers` flag, `machines --all` is typed under them,
//! then this Mac and each paired machine with its load. The decisions are here; the shell draws them.

use super::{Count, face};
use crate::features::Feature;
use crate::model::Model;
use crate::repos::Repo;
use crate::status_bar::Usage;
use crate::tasks::Group;
use crate::workers::Link;

/// What is typed over the rows.
pub const COMMAND: &str = "agents --all";
/// What is typed over the machines.
pub const MACHINES: &str = "machines --all";
/// The rows on a display: more are in pages, the page of the city's repository shown.
pub const ROWS: usize = 8;
/// The most agents a row draws a block each for.
pub const BLOCKS: usize = 12;
/// The rows of both lists that fit a display, and the machines' share when both are long.
const BOTH: usize = 9;
const MACHINES_LEAST: usize = 3;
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

/// A machine: this Mac, or a paired one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    /// `online`, `busy`, `connecting`, `reconnecting`, `offline`.
    pub state: &'static str,
    /// Percent, as is `memory`. None: not said, or its link is down.
    pub cpu: Option<u8>,
    pub memory: Option<u8>,
    /// Its load: a block a core, `BLOCKS` at most, each then the mean of the cores it stands for.
    pub cores: Vec<u8>,
    /// Its agents working or waiting: with every machine's, the rows' over them.
    pub agents: usize,
}

/// `cores` in at most `BLOCKS`, neighbours together: of 24 cores, each block is two.
fn blocks_of(cores: &[u8]) -> Vec<u8> {
    let n = cores.len().min(BLOCKS);
    let mean = |some: &[u8]| (some.iter().map(|c| usize::from(*c)).sum::<usize>() / some.len()) as u8;
    (0..n).map(|at| mean(&cores[at * cores.len() / n..(at + 1) * cores.len() / n])).collect()
}

/// How many rows and machines show, of `rows` and `machines`: what one list leaves, the other takes.
pub fn fit(rows: usize, machines: usize) -> (usize, usize) {
    let machines = machines.min(MACHINES_LEAST.max(BOTH - rows.min(ROWS)));
    (rows.min(ROWS).min(BOTH - machines), machines)
}

/// The rows that show, of `rows`, `most` at a time: the page the city's repository is on, and on each the one
/// of no repository (no city comes to it).
pub fn page(rows: &[Row], most: usize) -> Vec<&Row> {
    let (listed, none): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|row| row.dir.is_some());
    let most = most.saturating_sub(none.len().min(1)).max(1);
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
    /// Letters of `MACHINES` typed, once the rows are in: its cursor stays until the first machine is in.
    pub machines_typed: usize,
    /// Machines in.
    pub machines: usize,
    /// The city's row's cursor is lit: never while `MACHINES` has one.
    pub cursor: bool,
    /// Blinks since that row became the city's: a block's shade steps with it.
    pub beat: u64,
}

fn typed_by() -> u64 {
    TYPE_AT + COMMAND.len() as u64 * KEY_MS + RUN_MS
}

/// When every row is in.
fn rows_in() -> u64 {
    typed_by() + ROWS as u64 * ROW_MS
}

/// When the first machine is in.
fn machines_by() -> u64 {
    rows_in() + MACHINES.len() as u64 * KEY_MS + RUN_MS
}

/// When all of it is in, `machines` listed or not.
fn all_in(machines: bool) -> u64 {
    if machines { machines_by() + BOTH as u64 * ROW_MS } else { rows_in() }
}

/// The width it is sized by on a display of `w` by `h`: 16:9's at most, or a wider one would cut its rows.
pub fn wide(w: f32, h: f32) -> f32 {
    w.min(h * 16. / 9.)
}

/// How it looks `now`: begun `since` (`Curtain::listed`), its city's turn begun at `turn`, `machines` listed or not. Under
/// Reduce Motion (`still`) all of it at once, the cursor lit.
pub fn look(since: u64, turn: u64, now: u64, machines: bool, still: bool) -> Look {
    let most = if machines { (MACHINES.len(), BOTH) } else { (0, 0) };
    if still {
        let (machines_typed, machines) = most;
        return Look { typed: COMMAND.len(), rows: ROWS, machines_typed, machines, cursor: true, beat: 0 };
    }
    let t = now.saturating_sub(since);
    let letters = |from: u64, all: usize| (t.saturating_sub(from) / KEY_MS).min(all as u64) as usize;
    let lines = |from: u64, all: usize| t.checked_sub(from).map_or(0, |t| (t / ROW_MS + 1).min(all as u64) as usize);
    // From the turn, or once all is in: lit as it comes to a row.
    let beat = now.saturating_sub(turn.max(since.saturating_add(all_in(machines)))) / BLINK_MS;
    let types = machines && (rows_in()..machines_by()).contains(&t);
    Look {
        typed: letters(TYPE_AT, COMMAND.len()),
        rows: lines(typed_by(), ROWS),
        machines_typed: letters(rows_in(), most.0),
        machines: lines(machines_by(), most.1),
        cursor: !types && beat.is_multiple_of(2),
        beat,
    }
}

/// Its next frame: each `face::FRAME_MS` while it comes, then each blink. None under Reduce Motion.
pub fn wake(since: u64, turn: u64, now: u64, machines: bool, still: bool) -> Option<u64> {
    if still {
        return None;
    }
    let from = turn.max(since.saturating_add(all_in(machines)));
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

    /// This Mac, its load `here` as the status bar read it, then each paired machine in Machines' order. None
    /// with the `workers` flag off. Its agents are `curtain_board`'s at work or waiting, by where they run.
    pub fn curtain_machines(&self, now: u64, here: &Usage) -> Vec<Machine> {
        if !self.features.on(Feature::Workers) {
            return Vec::new();
        }
        let paired: Vec<Machine> = self
            .workers
            .iter()
            .map(|w| {
                // Its load while up only: the last reading is stale once its link is lost.
                let up = w.vitals.as_ref().filter(|_| w.link == Link::Up);
                let runs = |t: &&crate::tasks::Task| t.machine == Some(w.id) && t.group() == Some(Group::Running);
                Machine {
                    name: w.name.clone(),
                    state: w.state(now).word(),
                    cpu: up.map(|v| v.cpu),
                    memory: up.map(|v| v.memory),
                    cores: up.map_or_else(Vec::new, |v| blocks_of(&v.cores)),
                    agents: self.tasks.list.iter().filter(runs).count(),
                }
            })
            .collect();
        let tally = self.curtain_tally();
        let all: usize = tally.repos.iter().chain([&tally.elsewhere]).map(|n| n.working + n.waiting).sum();
        // The rest, terminal sessions too: they run here.
        let agents = all.saturating_sub(paired.iter().map(|m| m.agents).sum());
        let mac = Machine {
            name: "this Mac".into(),
            state: if agents == 0 { "online" } else { "busy" },
            cpu: here.cpu,
            memory: here.memory,
            cores: blocks_of(&here.cores),
            agents,
        };
        std::iter::once(mac).chain(paired).collect()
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
        let at = |t: u64| look(1_000, 1_000, 1_000 + t, false, false);
        assert_eq!((at(0).typed, at(0).rows), (0, 0));
        assert_eq!(at(TYPE_AT + 3 * KEY_MS).typed, 3);
        let run = typed_by();
        assert_eq!((at(run - 1).typed, at(run - 1).rows, at(run).rows), (COMMAND.len(), 0, 1));
        assert_eq!(at(rows_in()).rows, ROWS);
        let calm = look(1_000, 1_000, 1_000, false, true);
        assert_eq!((calm.typed, calm.rows, calm.cursor), (COMMAND.len(), ROWS, true));
        assert_eq!([wide(1600., 1000.), wide(5120., 1440.), wide(1080., 1920.)], [1600., 2560., 1080.]);
    }

    #[test]
    fn the_citys_cursor_blinks_and_is_lit_as_it_comes_to_a_row() {
        let turn = 60_000;
        let lit = |t: u64| look(1_000, turn, turn + t, false, false).cursor;
        assert_eq!([lit(0), lit(BLINK_MS - 1), lit(BLINK_MS), lit(2 * BLINK_MS)], [true, true, false, true]);
        assert_eq!(wake(1_000, turn, turn, false, false), Some(turn + BLINK_MS), "no frame between");
        assert_eq!(wake(1_000, turn, turn + BLINK_MS, false, false), Some(turn + 2 * BLINK_MS));
        assert_eq!(wake(1_000, 1_000, 1_000, false, false), Some(1_000 + face::FRAME_MS));
        assert_eq!(wake(1_000, turn, turn, false, true), None);
        // The clock's end: no overflow.
        assert!(wake(u64::MAX, u64::MAX, u64::MAX, false, false).is_some());
    }

    #[test]
    fn the_machines_are_typed_under_the_rows_and_one_cursor_shows_at_a_time() {
        let at = |t: u64| look(1_000, 1_000, 1_000 + t, true, false);
        let under = |t: u64| (at(t).machines_typed, at(t).machines, at(t).cursor);
        assert_eq!(under(rows_in() - 1), (0, 0, true), "the rows first");
        assert_eq!(under(rows_in() + 3 * KEY_MS), (3, 0, false), "its own cursor, not the row's");
        assert_eq!(under(machines_by()), (MACHINES.len(), 1, true));
        assert_eq!(under(all_in(true)), (MACHINES.len(), BOTH, true));
        assert_eq!(wake(1_000, 1_000, 1_000 + rows_in(), true, false), Some(1_000 + rows_in() + face::FRAME_MS));
        assert_eq!(wake(1_000, 1_000, 1_000 + all_in(true), true, false), Some(1_000 + all_in(true) + BLINK_MS));
        let calm = look(1_000, 1_000, 1_000, true, true);
        assert_eq!((calm.machines_typed, calm.machines), (MACHINES.len(), BOTH));
        let none = look(1_000, 1_000, 1_000 + all_in(true), false, false);
        assert_eq!((none.machines_typed, none.machines), (0, 0), "none listed");
    }

    #[test]
    fn both_lists_fit_and_one_takes_what_the_other_leaves() {
        assert_eq!([fit(4, 2), fit(20, 0), fit(20, 1)], [(4, 2), (ROWS, 0), (ROWS, 1)]);
        assert_eq!([fit(20, 20), fit(2, 20), fit(20, 2)], [(6, 3), (2, 7), (7, 2)]);
    }

    #[test]
    fn more_cores_than_blocks_share_them() {
        assert_eq!(blocks_of(&[1, 2, 3]), [1, 2, 3]);
        let many: Vec<u8> = (0..24).map(|n| if n < 2 { 100 } else { 0 }).collect();
        assert_eq!((blocks_of(&many).len(), blocks_of(&many)[..2].to_vec()), (BLOCKS, vec![100, 0]));
        assert!(blocks_of(&[]).is_empty() && blocks_of(&[50; 17]) == [50; BLOCKS]);
    }

    #[test]
    fn the_page_is_the_citys_and_a_waiting_agent_keeps_its_block() {
        let rows: Vec<Row> = (0..ROWS + 3).map(|at| row(at, at == ROWS + 1)).collect();
        assert_eq!(page(&rows, ROWS).len(), 3);
        assert_eq!(page(&rows[..ROWS], ROWS).len(), ROWS);
        assert!(page(&[], ROWS).is_empty());
        let none = Row { dir: None, ..row(0, false) };
        let full: Vec<Row> = (0..ROWS).map(|at| row(at, at == 0)).chain([none.clone()]).collect();
        assert_eq!((page(&full, ROWS).len(), page(&full, ROWS).last()), (ROWS, Some(&&none)), "on every page");
        let blocks = |n: Count| Row { count: n, ..row(0, true) }.blocks();
        assert_eq!(blocks(count(40, 5, 2)), count(BLOCKS - 2, 0, 2));
        assert_eq!(blocks(count(3, 40, 2)), count(3, BLOCKS - 5, 2));
        assert_eq!(blocks(count(3, 5, 40)), count(0, 0, BLOCKS));
    }
}
